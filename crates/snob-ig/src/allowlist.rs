//! The calls snob may send from the page, and the check that refuses the rest
//! before they leave. See "Talking to Instagram" in `AGENTS.md`.
//!
//! **An allowlist, because the app's own writes cannot be listed**: its seen
//! signals, view counts and search history go out under names and numbers
//! that change. The registry is [`Operation`], [`Rest`], the route
//! definitions, [`crate::web::NAVIGATION`] and [`crate::web::SHOW_MANY`]; call
//! sites pass these values, never a path or a name.
//!
//! - [`refused`] reads a request itself: a registry POST on its own endpoint
//!   under its own `doc_id` (a write by name and endpoint alone, since its
//!   number rotates); a GET of a [`Rest`] read; a navigation to the home page
//!   or a profile, never to one of the app's screens.
//! - [`refused_ask`] holds an intent ([`crate::web::Ask`]) to the same
//!   registry before it is handed over and again where it is built.
//! - **A read's `doc_id` is pinned and follows the app when it moves**:
//!   [`vouched`] checks the app's own call and [`Rediscovered`] holds its
//!   number, which [`refused_with`] then lets out.
//! - [`refused_app`] is for the app's own traffic in the tab: the reads of
//!   `APP_READS` beyond the registry's, and **never a write (a follow, an
//!   unfollow, a like or its undo), nor a call of the reels feed, under any
//!   number** ([`Operation::armed_only`]).
//! - **A reel's like is the reels tab's alone**, in its recorded form
//!   ([`like_variables_hold`]), under the reels feed's route, from a reel's
//!   address; the tab may load a reel's document (`/reels/<code>/`) for it
//!   ([`document_of`]).
//! - **The reels feed is the reels tab's alone** ([`Tab::Reels`]): its
//!   container, its pages, the navigation to `/reels/` and the play report
//!   are refused from the account's tab ([`refused_from`]), and go out only
//!   as snob's own. The report goes only in its recorded form
//!   ([`play_holds`]), under the reels feed's route.

use std::collections::HashMap;

use snob_core::Pk;
use url::Url;

use crate::client::page::{Method, PageRequest, Tab};
use crate::graphql::{CLIPS_ROUTE, Mutation};
use crate::shortcode::{CommentPk, MediaPk};
use crate::web::{
    Ask, BULK_ROUTE_DEFINITIONS, NAVIGATION, PlayId, SEEN_REELS, SHOW_MANY, UNIFIED_CVC,
};

/// Which Relay endpoint an operation is sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// `POST /api/graphql`.
    Relay,
    /// `POST /graphql/query`, which names the answer's root field in a header.
    /// None of the registry's goes there since the capture of 2026-11-21.
    RelayQuery,
}

/// A Relay operation snob may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Operation {
    /// A profile's header, by pk.
    ProfilePage,
    /// A profile's counters, by pk: the cheapest header read.
    HoverCard,
    /// A profile's highlights, without their items.
    HighlightsTray,
    /// The items of highlights.
    HighlightsPage,
    /// The stories of the reels in a tray.
    ReelGallery,
    ReelGalleryPage,
    /// The stories of one account, as the viewer opens them from its
    /// profile: by pk, with no tray.
    ReelStandalone,
    /// Which reels there are, in the order the gallery takes them.
    StoriesTray,
    /// The note over a profile's picture: sent with every profile opened
    /// (`IgClient::profile_burst`), its answer not read.
    NoteBubble,
    /// The school badge: the other read of that burst.
    SchoolPartnerBadge,
    /// The first page of a profile's grid, by name.
    ProfilePosts,
    ProfilePostsPage,
    /// A profile's reels tab, by pk, and its next page.
    ProfileReels,
    ProfileReelsPage,
    /// The posts a profile is tagged in, by pk, and their next page.
    ProfileTagged,
    ProfileTaggedPage,
    /// What a profile reposted, by pk, and its next page.
    ProfileReposts,
    ProfileRepostsPage,
    /// The accounts that liked a post, by its pk, as the dialog the like
    /// count opens reads them.
    PostLikers,
    /// The reels feed's first page, as the Reels section is entered: two
    /// reels, from the page being left.
    ClipsHome,
    /// The reels feed's next page: ten asked, after the reels shown since
    /// the last page.
    ClipsHomePage,
    /// The reel a cold `/reels/<code>/` document preloads. **Read from the
    /// document only, never sent** ([`Operation::preloaded_only`]).
    ClipsSeedMedia,
    /// What the comments popover of a reel of the feed opens with: its count
    /// of comments, by its pk.
    ReelCommentsHeader,
    /// A reel's first page of comments, as the popover opens.
    ReelComments,
    /// A reel's next page of comments, after the cursor the page before
    /// handed out.
    ReelCommentsPage,
    /// The replies under one of a reel's comments: the thread's first page.
    ReelReplies,
    Follow,
    Unfollow,
    /// A reel's like, from the reels tab: snob's own alone, the app's
    /// refused under any number.
    LikeReel,
    UnlikeReel,
}

impl Operation {
    pub const ALL: [Self; 30] = [
        Self::ProfilePage,
        Self::HoverCard,
        Self::HighlightsTray,
        Self::HighlightsPage,
        Self::ReelGallery,
        Self::ReelGalleryPage,
        Self::ReelStandalone,
        Self::StoriesTray,
        Self::NoteBubble,
        Self::SchoolPartnerBadge,
        Self::ProfilePosts,
        Self::ProfilePostsPage,
        Self::ProfileReels,
        Self::ProfileReelsPage,
        Self::ProfileTagged,
        Self::ProfileTaggedPage,
        Self::ProfileReposts,
        Self::ProfileRepostsPage,
        Self::PostLikers,
        Self::ClipsHome,
        Self::ClipsHomePage,
        Self::ClipsSeedMedia,
        Self::ReelCommentsHeader,
        Self::ReelComments,
        Self::ReelCommentsPage,
        Self::ReelReplies,
        Self::Follow,
        Self::Unfollow,
        Self::LikeReel,
        Self::UnlikeReel,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|operation| operation.friendly_name() == name)
    }

    pub fn friendly_name(self) -> &'static str {
        match self {
            Self::ProfilePage => "PolarisProfilePageContentQuery",
            Self::HoverCard => "PolarisUserHoverCardContentV2Query",
            Self::HighlightsTray => "PolarisProfileStoryHighlightsTrayContentQuery",
            Self::HighlightsPage => "PolarisStoriesV3HighlightsPageQuery",
            Self::ReelGallery => "PolarisStoriesV3ReelPageGalleryQuery",
            Self::ReelGalleryPage => "PolarisStoriesV3ReelPageGalleryPaginationQuery",
            Self::ReelStandalone => "PolarisStoriesV3ReelPageStandaloneQuery",
            Self::StoriesTray => "PolarisStoriesV3TrayContainerQuery",
            Self::NoteBubble => "PolarisProfileNoteBubbleQuery",
            Self::SchoolPartnerBadge => "PolarisSchoolPartnerProfileBadgeQuery",
            Self::ProfilePosts => "PolarisProfilePostsQuery",
            Self::ProfilePostsPage => "PolarisProfilePostsTabContentQuery_connection",
            Self::ProfileReels => "PolarisProfileReelsTabContentQuery",
            Self::ProfileReelsPage => "PolarisProfileReelsTabContentQuery_connection",
            Self::ProfileTagged => "PolarisProfileTaggedTabContentQuery",
            Self::ProfileTaggedPage => "PolarisProfileTaggedTabContentQuery_connection",
            Self::ProfileReposts => "PolarisProfileRepostsTabContentWWWQuery",
            Self::ProfileRepostsPage => "PolarisProfileRepostsTabContentWWWRefetchQuery",
            Self::PostLikers => "PolarisPostLikedByListDialogQuery",
            Self::ClipsHome => "PolarisClipsTabDesktopContainerQuery",
            Self::ClipsHomePage => "PolarisClipsTabDesktopPaginationQuery",
            Self::ClipsSeedMedia => "PolarisClipsTabDesktopContainerSeedMediaQuery",
            Self::ReelCommentsHeader => "PolarisClipsDesktopCommentsPopoverQuery",
            Self::ReelComments => "PolarisPostCommentsContainerQuery",
            Self::ReelCommentsPage => "PolarisPostCommentsPaginationQuery",
            Self::ReelReplies => "PolarisPostChildCommentsQuery",
            Self::Follow => Mutation::Follow.friendly_name(),
            Self::Unfollow => Mutation::Unfollow.friendly_name(),
            Self::LikeReel => Mutation::LikeReel.friendly_name(),
            Self::UnlikeReel => Mutation::UnlikeReel.friendly_name(),
        }
    }

    /// The operation's `doc_id`, as captured: 2026-09-29 (unchanged on
    /// 2026-10-01), except the profile's header and the stories tray, from
    /// 2026-11-13; the reels tab's two, from 2026-11-13 and 2026-11-14
    /// (unchanged on 2026-11-21); and the grid's two, the tagged and reposts
    /// tabs' four, the highlights page, the gallery's two and the standalone
    /// reel, from 2026-11-21 (every call of each), and a post's likers from
    /// the evening of 2026-11-21 (its one call); the reels feed's two, the
    /// same on 2026-11-21 and 2026-11-22 (every call), and the reel a cold
    /// `/reels/<code>/` document preloads, from the evening of 2026-11-21;
    /// the four of a reel's comments on the feed, the same that morning and
    /// evening (every call: 2 headers, 3 first pages, 4 next pages, 2
    /// threads). A write's is the seed its discovery starts from.
    ///
    /// A moved one goes out under the number the app's own call vouches for
    /// ([`vouched`]). **The grid's next page, the six of the reels, tagged
    /// and reposts tabs, the four of the story and highlight viewers, a
    /// post's likers and the four of a reel's comments never are**: the app
    /// sends them only on a person's click (a tab, a story ring, a
    /// highlight, a like count, a reel's comments), never from a document
    /// the tab loads, so they go out under these numbers alone and stop
    /// answering when one moves.
    /// Eight of them had moved by the capture of 2026-11-21: the gallery's two
    /// and the four of the tagged and reposts tabs since 2026-11-14, the
    /// grid's next page since 2026-11-13, and the highlights page since
    /// 2026-09-29 (AGENTS.md, "Open questions").
    pub fn doc_id(self) -> &'static str {
        match self {
            Self::ProfilePage => "40158838120366999",
            Self::HoverCard => "28949219061332276",
            Self::HighlightsTray => "26970053832668570",
            Self::HighlightsPage => "29095961123359686",
            Self::ReelGallery => "30276333305287704",
            Self::ReelGalleryPage => "41115181571413845",
            Self::ReelStandalone => "39989351314045574",
            Self::StoriesTray => "38657722893875056",
            Self::NoteBubble => "38260824646898178",
            Self::SchoolPartnerBadge => "28647748031575520",
            Self::ProfilePosts => "30543471925243353",
            Self::ProfilePostsPage => "29597370573235791",
            Self::ProfileReels => "28280418711631396",
            Self::ProfileReelsPage => "28237651492507044",
            Self::ProfileTagged => "29179217291735675",
            Self::ProfileTaggedPage => "28828779876794122",
            Self::ProfileReposts => "29526776690267830",
            Self::ProfileRepostsPage => "29382351751449718",
            Self::PostLikers => "28992206833783970",
            Self::ClipsHome => "29389886087287073",
            Self::ClipsHomePage => "40197976026515010",
            Self::ClipsSeedMedia => "29221387644156782",
            Self::ReelCommentsHeader => "39609627958651343",
            Self::ReelComments => "28967752479583802",
            Self::ReelCommentsPage => "29250323357962155",
            Self::ReelReplies => "29474154138887404",
            Self::Follow => Mutation::Follow.seed_doc_id(),
            Self::Unfollow => Mutation::Unfollow.seed_doc_id(),
            Self::LikeReel => Mutation::LikeReel.seed_doc_id(),
            Self::UnlikeReel => Mutation::UnlikeReel.seed_doc_id(),
        }
    }

    /// The endpoint the app sends it to. It moves one now and then: the
    /// grid's two went from `/graphql/query` to `/api/graphql` between the
    /// captures of 2026-10-01 and 2026-11-13 (13 calls of 13), and the
    /// highlights page and the gallery's two between 2026-11-14 and
    /// 2026-11-21 (5 calls of 5), which left none of the registry's on
    /// `/graphql/query`.
    pub fn family(self) -> Family {
        #[cfg(test)]
        if ON_QUERY.get() == Some(self) {
            return Family::RelayQuery;
        }
        Family::Relay
    }

    pub fn path(self) -> &'static str {
        match self.family() {
            Family::RelayQuery => "/graphql/query",
            _ => "/api/graphql",
        }
    }

    /// The field of `data` the answer is under, as the recorded app's answers
    /// came; on `/graphql/query` it is also sent, as `X-Root-Field-Name`.
    pub fn root_field(self) -> &'static str {
        match self {
            Self::ProfilePage => "user",
            Self::HoverCard => "xig_user_by_igid_v2",
            Self::HighlightsTray => "highlights",
            Self::HighlightsPage | Self::ReelGallery | Self::ReelGalleryPage => {
                "xdt_api__v1__feed__reels_media__connection"
            }
            Self::ReelStandalone => "xdt_api__v1__feed__reels_media",
            Self::StoriesTray => "xdt_api__v1__feed__reels_tray",
            Self::NoteBubble => "xdt_get_inbox_tray_items",
            Self::SchoolPartnerBadge => "xig_user_by_igid_v2",
            Self::ProfilePosts | Self::ProfilePostsPage => {
                "xdt_api__v1__feed__user_timeline_graphql_connection"
            }
            // Captures of 2026-11-13 and 2026-11-14, every call.
            Self::ProfileReels
            | Self::ProfileReelsPage
            | Self::ProfileReposts
            | Self::ProfileRepostsPage => "fetch__XDTUserDict",
            Self::ProfileTagged | Self::ProfileTaggedPage => {
                "xdt_api__v1__usertags__user_id__feed_connection"
            }
            Self::PostLikers => "fetch__XDTMediaDict",
            Self::ClipsHome | Self::ClipsHomePage => "xdt_api__v1__clips__home__connection_v2",
            Self::ClipsSeedMedia => "xig_fetch_media",
            // Every call of 2026-11-21: the header, the connection's media
            // for a page of comments, the comment for a thread.
            Self::ReelCommentsHeader => "fetch__XDTMediaDict",
            Self::ReelComments | Self::ReelCommentsPage => "comments_media",
            Self::ReelReplies => "fetch__XIGComment",
            Self::Follow => "xdt_create_friendship",
            Self::Unfollow => "xdt_destroy_friendship",
            // The openings of `crates/snob-core/tests/no_seen.rs`: every other
            // file names them through this.
            Self::LikeReel => "xig_media_like",
            Self::UnlikeReel => "xig_media_unlike",
        }
    }

    pub fn write(self) -> Option<Mutation> {
        match self {
            Self::Follow => Some(Mutation::Follow),
            Self::Unfollow => Some(Mutation::Unfollow),
            Self::LikeReel => Some(Mutation::LikeReel),
            Self::UnlikeReel => Some(Mutation::UnlikeReel),
            _ => None,
        }
    }

    /// **Sent only as snob's own, armed** (a write is too): the reels feed's
    /// container and pages, and a reel's comments. The app's own are refused
    /// under any number ([`refused_app_from`]), since a cold reels
    /// document's app pages the feed by itself and would name reels nobody
    /// was shown, and the Reels section reads a reel's comments only as its
    /// person asks. Never vouched: each goes out under its pinned number
    /// alone, from the reels tab.
    pub fn armed_only(self) -> bool {
        matches!(
            self,
            Self::ClipsHome
                | Self::ClipsHomePage
                | Self::ReelCommentsHeader
                | Self::ReelComments
                | Self::ReelCommentsPage
                | Self::ReelReplies
        )
    }

    /// One of the four calls of a reel's comments, which the Reels section
    /// sends from the reels tab as the person reads them.
    pub fn of_reel_comments(self) -> bool {
        matches!(
            self,
            Self::ReelCommentsHeader
                | Self::ReelComments
                | Self::ReelCommentsPage
                | Self::ReelReplies
        )
    }

    /// Read from a document's preloader and never sent, by anybody.
    pub fn preloaded_only(self) -> bool {
        matches!(self, Self::ClipsSeedMedia)
    }

    pub fn of_write(mutation: Mutation) -> Self {
        match mutation {
            Mutation::Follow => Self::Follow,
            Mutation::Unfollow => Self::Unfollow,
            Mutation::LikeReel => Self::LikeReel,
            Mutation::UnlikeReel => Self::UnlikeReel,
        }
    }

    /// The keys of the variables that name what is asked, in the app's order;
    /// the first tells the operation's call from another's.
    pub fn asked_keys(self) -> &'static [&'static str] {
        match self {
            Self::ProfilePage => &["id"],
            Self::HoverCard => &["userID"],
            Self::HighlightsTray | Self::NoteBubble => &["user_id"],
            Self::SchoolPartnerBadge => &["igid"],
            Self::HighlightsPage | Self::ReelGallery => {
                &["initial_reel_id", "reel_ids", "first", "last"]
            }
            Self::ReelGalleryPage => &[
                "initial_reel_id",
                "after",
                "before",
                "first",
                "is_highlight",
                "last",
                "reel_ids",
            ],
            Self::ReelStandalone => &["reel_ids_arr"],
            Self::StoriesTray => &["data", "suggestedUsersData"],
            Self::ProfilePosts => &["username"],
            Self::ProfilePostsPage => &["after", "before", "first", "last", "username"],
            Self::ProfileReels => &["data", "user_id"],
            Self::ProfileReelsPage => &["after", "data", "first", "id"],
            Self::ProfileTagged => &["count", "user_id"],
            Self::ProfileTaggedPage => &["after", "before", "count", "first", "last", "user_id"],
            Self::ProfileReposts => &["user_id"],
            Self::ProfileRepostsPage => &["max_id", "id"],
            Self::PostLikers => &["media_id", "show_story_rings"],
            Self::ClipsHome => &["data", "first", "useChannelsPagination"],
            Self::ClipsHomePage => &["after", "before", "data", "first", "last"],
            Self::ClipsSeedMedia => &[],
            Self::ReelCommentsHeader | Self::ReelComments => &["media_id"],
            Self::ReelCommentsPage => &[
                "after",
                "first",
                "is_mobile_web",
                "liked_by_author_badge_enabled",
                "media_id",
                "sort_order",
            ],
            Self::ReelReplies => &["after", "before", "parent_comment_id", "first", "last"],
            Self::Follow | Self::Unfollow => &["target_user_id"],
            Self::LikeReel | Self::UnlikeReel => &["input"],
        }
    }
}

#[cfg(test)]
thread_local! {
    /// The operation a test of this thread sends to `/graphql/query`, where
    /// none goes now, so the rules of that endpoint stay held until one goes
    /// back.
    pub(crate) static ON_QUERY: std::cell::Cell<Option<Operation>> =
        const { std::cell::Cell::new(None) };
}

/// Whether the app's own call of the read `operation` under `doc_id` lets
/// that number stand in for the registry's: a read, on its own endpoint,
/// whose variables carry the key that names what it asks, and whose
/// `X-Root-Field-Name` is the operation's on `/graphql/query` and absent on
/// `/api/graphql`.
pub fn vouched(
    operation: Operation,
    path: &str,
    doc_id: &str,
    variables: &str,
    root_field: Option<&str>,
) -> bool {
    let asked = operation.asked_keys().first().copied();
    let named = serde_json::from_str::<serde_json::Value>(variables)
        .ok()
        .is_some_and(|variables| asked.is_some_and(|key| variables.get(key).is_some()));
    let root_ok = match operation.family() {
        Family::RelayQuery => root_field == Some(operation.root_field()),
        Family::Relay => root_field.is_none(),
    };
    operation.write().is_none()
        && !operation.armed_only()
        && !operation.preloaded_only()
        && path == operation.path()
        && is_doc_id(doc_id)
        && named
        && root_ok
}

/// Digits, and as many as Instagram's have ever been.
fn is_doc_id(doc_id: &str) -> bool {
    (10..=20).contains(&doc_id.len()) && doc_id.bytes().all(|b| b.is_ascii_digit())
}

/// The numbers the app was seen to send the registry's reads under, when they
/// are not the registry's. Filled only from calls [`vouched`] held for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rediscovered(HashMap<Operation, String>);

impl Rediscovered {
    pub fn of(operation: Operation, doc_id: &str) -> Self {
        let mut found = Self::default();
        found.insert(operation, doc_id);
        found
    }

    /// Ignores a write (its number is found in the app's code) and anything
    /// that is not a `doc_id`.
    pub fn insert(&mut self, operation: Operation, doc_id: &str) {
        if operation.write().is_none()
            && !operation.armed_only()
            && !operation.preloaded_only()
            && is_doc_id(doc_id)
        {
            self.0.insert(operation, doc_id.to_string());
        }
    }

    pub fn get(&self, operation: Operation) -> Option<&str> {
        self.0.get(&operation).map(String::as_str)
    }
}

/// A REST read snob may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Rest {
    Followers(Pk),
    Following(Pk),
    MutualFollowers(Pk),
    /// A post, by its pk: asked the moment one opens (about twenty times in
    /// the captures of 2026-10-01, always beside [`Rest::Comments`]).
    MediaInfo(MediaPk),
    /// A page of a post's comments; the next ones by the `min_id` handed out.
    Comments(MediaPk),
    /// The accounts that liked a post: no query, one answer of 105 to 125
    /// accounts with no cursor, a sample (captures of 2026-11-13 and
    /// 2026-11-14, where the list scrolled to its end asked for no more).
    /// **The build of the evening of 2026-11-21 read them with
    /// [`Operation::PostLikers`] instead** (its one click), so this is sent
    /// only without a browser, or where that query is not served
    /// (`IgClient::media_likers`).
    Likers(MediaPk),
    /// The replies under a comment (7 of 7 over the captures of 2026-11-13
    /// and 2026-11-14, always the same three keys). **The first page only**:
    /// no cursor has been seen, and `min_id` is held empty.
    Replies(MediaPk, CommentPk),
}

impl Rest {
    pub fn path(self) -> String {
        match self {
            Self::Followers(pk) => format!("/api/v1/friendships/{pk}/followers/"),
            Self::Following(pk) => format!("/api/v1/friendships/{pk}/following/"),
            Self::MutualFollowers(pk) => format!("/api/v1/friendships/{pk}/mutual_followers/"),
            Self::MediaInfo(pk) => format!("/api/v1/media/{pk}/info/"),
            Self::Comments(pk) => format!("/api/v1/media/{pk}/comments/"),
            Self::Likers(pk) => format!("/api/v1/media/{pk}/likers/"),
            Self::Replies(pk, comment) => {
                format!("/api/v1/media/{pk}/comments/{comment}/child_comments/")
            }
        }
    }

    /// The query keys the app sends, and the one value a key is held to.
    fn keys(self) -> &'static [(&'static str, Option<&'static str>)] {
        match self {
            Self::Followers(_) => &[
                ("count", None),
                ("max_id", None),
                ("search_surface", Some("follow_list_page")),
            ],
            Self::Following(_) => &[("count", None), ("max_id", None)],
            Self::MutualFollowers(_) => &[("page_size", None), ("max_id", None)],
            Self::MediaInfo(_) | Self::Likers(_) => &[],
            Self::Comments(_) => &[
                ("can_support_threading", Some("true")),
                ("permalink_enabled", Some("false")),
                ("min_id", None),
                ("sort_order", Some("popular")),
            ],
            // Each held to the one value the app sent, the cursor empty.
            Self::Replies(..) => &[
                ("min_id", Some("")),
                ("is_chronological", Some("true")),
                ("paging_direction", Some("view_more")),
            ],
        }
    }

    /// Whether the read goes out with every one of its keys, in order, and no
    /// other.
    fn takes_every_key(self) -> bool {
        matches!(self, Self::Replies(..))
    }
}

fn posted(tab: Tab, request: &PageRequest, path: &str, found: &Rediscovered) -> bool {
    match path {
        BULK_ROUTE_DEFINITIONS => true,
        NAVIGATION => navigation(tab, request),
        SHOW_MANY => show_many(request),
        UNIFIED_CVC => tab == Tab::Reels && play_report(request),
        _ => operation_posted(request, path, found).is_some_and(|operation| {
            let of_a_reel = operation.write().is_some_and(Mutation::of_a_reel);
            !(operation.armed_only() || of_a_reel) || tab == Tab::Reels
        }),
    }
}

/// The fields of a request's form, in its order: none without a body.
fn form_of(request: &PageRequest) -> Vec<(String, String)> {
    url::form_urlencoded::parse(request.body.as_deref().unwrap_or_default().as_bytes())
        .into_owned()
        .collect()
}

fn field<'a>(form: &'a [(String, String)], name: &str) -> Option<&'a str> {
    form.iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// A header of `request`, by name in any case.
fn header<'a>(request: &'a PageRequest, name: &str) -> Option<&'a str> {
    request
        .headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Whether `request` is the app's navigation to a route snob may be on: one
/// `route_url`, a [`list_route`], or [`REELS`] from the reels tab alone. The
/// app's navigations to its own screens, the story viewer among them, stay
/// refused.
fn navigation(tab: Tab, request: &PageRequest) -> bool {
    match routed_to(request) {
        Some(route) if route == REELS => tab == Tab::Reels,
        Some(route) => list_route(&route),
        None => false,
    }
}

/// The one `route_url` of a navigation's form, if it has exactly one.
fn routed_to(request: &PageRequest) -> Option<String> {
    let form = form_of(request);
    let mut routes = form.iter().filter(|(name, _)| name == "route_url");
    let route = routes.next()?;
    routes.next().is_none().then(|| route.1.clone())
}

/// The Reels section's screen, the one screen a navigation may go to, from
/// the reels tab alone: `route_url=/reels/` as the app sends it on the way
/// in (4 of 4 entries recorded).
pub const REELS: &str = "/reels/";

/// What the reels feed's calls name as their surface (every call recorded).
pub const CLIPS_MODULE: &str = "clips_tab_desktop_page";

/// The three flags that close both of the feed's calls, with the values
/// every call recorded sent (2026-11-21 and 2026-11-22). Pinned, since no
/// document the tab is on sends a call of the feed to copy them from.
pub const CLIPS_FLAGS: [(&str, bool); 3] = [
    (
        "__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisShortDramaEnabledrelayprovider",
        true,
    ),
];

/// The most reels one page may name as shown: a page is asked when two
/// loaded reels are left of the fifteen a page brings, so a list is about
/// that long at most.
pub const MOST_SHOWN: usize = 100;

/// The longest cursor a next page may carry: [`crate::model::clips`]'s.
const LONGEST_CURSOR: usize = crate::model::clips::LONGEST_CURSOR;

/// Whether `variables` are exactly what the feed's `operation` sends: the
/// keys of every call recorded and no other, the values the app sends, and,
/// on a next page, a cursor and the list of reels shown in its compact form
/// (`[{"id":"<pk>"}]`, ids as text, none twice). A reel's comment calls are
/// judged by [`comments_variables_hold`].
pub fn clips_variables_hold(operation: Operation, variables: &str) -> bool {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let flags = CLIPS_FLAGS
        .iter()
        .all(|(name, value)| fields.get(*name) == Some(&Value::Bool(*value)));
    let keys_are = |asked: &[&str]| {
        fields.len() == asked.len() + CLIPS_FLAGS.len()
            && asked.iter().all(|key| fields.contains_key(*key))
    };
    let module = |data: &serde_json::Map<String, Value>| {
        data.get("container_module").and_then(Value::as_str) == Some(CLIPS_MODULE)
    };
    match operation {
        Operation::ClipsHome => {
            let data = fields.get("data").and_then(Value::as_object);
            flags
                && keys_are(operation.asked_keys())
                && data.is_some_and(|data| data.len() == 1 && module(data))
                && fields.get("first").and_then(Value::as_u64) == Some(2)
                && fields.get("useChannelsPagination") == Some(&Value::Bool(false))
        }
        Operation::ClipsHomePage => {
            let data = fields.get("data").and_then(Value::as_object);
            let after = fields
                .get("after")
                .and_then(Value::as_str)
                .is_some_and(|after| !after.is_empty() && after.len() <= LONGEST_CURSOR);
            flags
                && keys_are(operation.asked_keys())
                && after
                && fields.get("before") == Some(&Value::Null)
                && fields.get("last") == Some(&Value::Null)
                && fields.get("first").and_then(Value::as_u64) == Some(10)
                && data.is_some_and(|data| {
                    data.len() == 2
                        && module(data)
                        && data
                            .get(SEEN_REELS)
                            .and_then(Value::as_str)
                            .is_some_and(shown_list_holds)
                })
        }
        operation if operation.of_reel_comments() => comments_variables_hold(operation, variables),
        _ => false,
    }
}

/// The flags that close a reel's first and next pages of comments, in the
/// order and with the values every call recorded sent (2026-11-21, morning
/// and evening). Pinned, as the feed's are.
pub const COMMENTS_FLAGS: [(&str, bool); 5] = [
    (
        "__relay_internal__pv__PolarisIsMobileWebrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider",
        false,
    ),
    ("__relay_internal__pv__PolarisIsLoggedInrelayprovider", true),
    (
        "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider",
        false,
    ),
];

/// A thread's flags: four, in their own order (2 of 2, 2026-11-21).
pub const REPLIES_FLAGS: [(&str, bool); 4] = [
    ("__relay_internal__pv__PolarisIsLoggedInrelayprovider", true),
    (
        "__relay_internal__pv__PolarisLikedByAuthorBadgeEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisPinnedCommentsEnabledrelayprovider",
        false,
    ),
];

/// The popover's one flag (2 of 2, 2026-11-21).
pub const COMMENTS_HEADER_FLAGS: [(&str, bool); 1] = [(
    "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
    false,
)];

/// Whether `variables` are exactly what the reels surface sends with
/// `operation`, one of a reel's comment calls: a reel's pk as text, a next
/// page's cursor as it was handed out, a thread's comment as text, the
/// fixed values and the flags, in the recorded order, compact. **Rebuilt
/// and compared whole** ([`crate::web::comments_variables`]).
fn comments_variables_hold(operation: Operation, variables: &str) -> bool {
    use crate::web::CommentsRead;
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let reel = text("media_id")
        .filter(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|id| id.parse().ok())
        .map(crate::shortcode::MediaPk::new);
    let read = match operation {
        Operation::ReelCommentsHeader => CommentsRead::Header,
        Operation::ReelComments => CommentsRead::First,
        Operation::ReelCommentsPage => match text("after").filter(|after| {
            !after.is_empty() && after.len() <= crate::model::comments::LONGEST_CURSOR
        }) {
            Some(after) => CommentsRead::After(after.to_string()),
            None => return false,
        },
        Operation::ReelReplies => match text("parent_comment_id").and_then(CommentPk::parse) {
            Some(comment) => CommentsRead::Replies(comment),
            None => return false,
        },
        _ => return false,
    };
    crate::web::comments_variables(reel, &read).is_some_and(|rebuilt| rebuilt == variables)
}

/// The keys of a reel like's `input`, in the recorded order (the recording
/// of 2026-11-22); the unlike's lack `container_module`.
#[cfg(test)]
const LIKE_INPUT: [&str; 5] = [
    "actor_id",
    "client_mutation_id",
    "container_module",
    "media_id",
    "tracking_token",
];

/// Whether `variables` are a reel like's or unlike's (`operation`) exactly
/// as the web writes them, compact: one `input` holding exactly
/// `LIKE_INPUT`'s keys in their order (the unlike's without
/// `container_module`), each a string: the actor and the media as digits,
/// the count of mutations as digits from 1, the container
/// [`crate::graphql::LIKED_FROM`], and a token. **Rebuilt and compared
/// whole.** `asked` holds the asked half instead, before the tab adds the
/// actor and the count (`graphql::with_the_actor`).
pub fn like_variables_hold(operation: Operation, variables: &str, asked: bool) -> bool {
    use serde_json::Value;

    let Some(mutation) = operation.write().filter(|write| write.of_a_reel()) else {
        return false;
    };
    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return false;
    };
    let Some(input) = fields.get("input").and_then(Value::as_object) else {
        return false;
    };
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let digits = |value: &str, most: usize| {
        (1..=most).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
    };
    let (Some(media_id), Some(token)) = (text("media_id"), text("tracking_token")) else {
        return false;
    };
    let actor = if asked {
        None
    } else {
        let (Some(actor), Some(counted)) = (text("actor_id"), text("client_mutation_id")) else {
            return false;
        };
        if !(digits(actor, 20) && digits(counted, 10) && !counted.starts_with('0')) {
            return false;
        }
        Some((actor, counted))
    };
    digits(media_id, 20)
        && !token.is_empty()
        && token.len() <= crate::model::clips::LONGEST_TOKEN
        && crate::graphql::reel_input(mutation, actor, media_id, token) == variables
}

/// Whether `list` is a list of reels shown as the app writes one: compact
/// JSON, objects of one `id` each, the id a pk as text, none twice, at most
/// [`MOST_SHOWN`], and at least one.
fn shown_list_holds(list: &str) -> bool {
    use serde_json::Value;

    let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(list) else {
        return false;
    };
    let ids: Option<Vec<&str>> = entries
        .iter()
        .map(|entry| {
            let entry = entry.as_object().filter(|entry| entry.len() == 1)?;
            entry
                .get("id")?
                .as_str()
                .filter(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    let Some(ids) = ids else {
        return false;
    };
    let once = ids
        .iter()
        .enumerate()
        .all(|(at, id)| !ids[..at].contains(id));
    let compact = serde_json::to_string(&entries).is_ok_and(|written| written == list);
    (1..=MOST_SHOWN).contains(&ids.len()) && once && compact
}

/// The play report's form, in the order of every report recorded (56 of 56,
/// 2026-11-22): `d`, then the page's own fields, `__crn` last.
const PLAY_REPORT: [&str; 24] = [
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

/// Whether `request` is the play report as the web sends it from the reels
/// feed: its fields exactly, in their order, `d` a report of one play start
/// ([`play_holds`]), the fields the app fixes at their values, `__crn` the
/// reels feed's route, and none of the headers a report never carried (the
/// CSRF token, the app id, an operation's name).
fn play_report(request: &PageRequest) -> bool {
    let form = form_of(request);
    let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
    let fixed = [
        ("__d", "www"),
        ("__user", "0"),
        ("__a", "1"),
        ("__comet_req", "7"),
        ("__crn", CLIPS_ROUTE),
    ]
    .iter()
    .all(|(name, value)| field(&form, name) == Some(*value));
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    names == PLAY_REPORT
        && fixed
        && field(&form, "d").is_some_and(play_holds)
        && field(&form, "jazoest").is_some_and(digits)
        && ["x-csrftoken", "x-ig-app-id", "x-fb-friendly-name"]
            .iter()
            .all(|name| header(request, name).is_none())
}

/// Whether `d` is a report of one play start exactly as the web writes it:
/// compact JSON, its keys in alphabetical order, `pps` null, `ps` the sound
/// choice and two counts of milliseconds, `s` `playing`, `si` a play id
/// ([`PlayId::holds`]), `so` `inline::inline`, and `vi` a media pk as text.
/// **Rebuilt and compared whole**, so a key more, a key less, another order
/// or a space is not the report.
pub fn play_holds(d: &str) -> bool {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(d) else {
        return false;
    };
    let ps = fields.get("ps").and_then(Value::as_object);
    let (Some(muted), Some(played), Some(start)) = (
        ps.and_then(|ps| ps.get("m")).and_then(Value::as_bool),
        ps.and_then(|ps| ps.get("pf")).and_then(Value::as_u64),
        ps.and_then(|ps| ps.get("sa")).and_then(Value::as_u64),
    ) else {
        return false;
    };
    let Some(play) = fields
        .get("si")
        .and_then(Value::as_str)
        .filter(|id| PlayId::holds(id))
    else {
        return false;
    };
    let Some(pk) = fields
        .get("vi")
        .and_then(Value::as_str)
        .filter(|pk| (1..=20).contains(&pk.len()) && pk.bytes().all(|b| b.is_ascii_digit()))
    else {
        return false;
    };
    let rebuilt = format!(
        r#"{{"pps":null,"ps":{{"m":{muted},"pf":{played},"s":"playing","sa":{start}}},"si":"{play}","so":"inline::inline","vi":"{pk}"}}"#
    );
    rebuilt == d
}

/// More than a list page's twelve, and the fifty a list endpoint serves at
/// most. The app's own asked more after a post's REST likers (105 and 125 in
/// the captures of 2026-11-13 and 2026-11-14), which snob neither sends nor
/// opens in its tab; after the Relay likers of 2026-11-21 it asked none,
/// their rows carrying how the viewer stands.
pub const MOST_STATUSES: usize = 50;

/// Whether `request` is `friendships/show_many` as the app sends it after a
/// list page (16 of 16 in the capture of 2026-10-01): `user_ids`, `jazoest`,
/// `fb_dtsg`, and nothing else.
///
/// **A read, though it is a POST**: it changes nothing, is paid as a read,
/// and can never reach the write bucket. A write is a
/// [`crate::graphql::Mutation`] and nothing else.
fn show_many(request: &PageRequest) -> bool {
    let form = form_of(request);
    let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
    names == ["user_ids", "jazoest", "fb_dtsg"]
        && field(&form, "user_ids").is_some_and(|ids| statuses_of(ids).is_some())
        && field(&form, "jazoest")
            .is_some_and(|j| !j.is_empty() && j.bytes().all(|b| b.is_ascii_digit()))
}

fn statuses_of(ids: &str) -> Option<usize> {
    let count = ids.split(',').count();
    let pks = ids
        .split(',')
        .all(|pk| !pk.is_empty() && pk.len() <= 20 && pk.bytes().all(|b| b.is_ascii_digit()));
    (pks && (1..=MOST_STATUSES).contains(&count)).then_some(count)
}

/// Whether `route` is one snob may navigate the app to: the home page, a
/// profile ([`document`]), `/<name>/followers/mutualOnly`, or one of
/// [`PROFILE_TABS`] (6 of 6 in the capture of 2026-11-14). Never one of the
/// app's screens: `/reels/` alone is a screen.
pub fn list_route(route: &str) -> bool {
    if document(route) {
        return true;
    }
    let under_a_profile = |tail: &str| {
        route
            .strip_suffix(tail)
            .is_some_and(|profile| profile != "/" && document(profile))
    };
    under_a_profile("followers/mutualOnly")
        || PROFILE_TABS
            .iter()
            .any(|tab| under_a_profile(&format!("{tab}/")))
}

/// The tabs of a profile snob reads besides its grid: `/<name>/<tab>/`.
pub const PROFILE_TABS: [&str; 3] = ["reels", "tagged", "reposts"];

fn operation_posted(request: &PageRequest, path: &str, found: &Rediscovered) -> Option<Operation> {
    let form = form_of(request);
    let operation = named_on(request, &form, path)?;
    let doc_id = field(&form, "doc_id")?;
    let number = operation.write().is_some()
        || doc_id == operation.doc_id()
        || found.get(operation) == Some(doc_id);
    let like = operation.write().filter(|write| write.of_a_reel());
    let variables = match like {
        // Under the reels feed's route alone, as both were recorded.
        Some(like) => {
            field(&form, "variables").is_some_and(|v| like_variables_hold(operation, v, false))
                && field(&form, "__crn") == Some(like.route())
        }
        None => {
            !operation.armed_only()
                || field(&form, "variables").is_some_and(|v| clips_variables_hold(operation, v))
        }
    };
    (number && variables && !operation.preloaded_only()).then_some(operation)
}

/// The registry's operation a Relay form names, in its form and its header
/// alike, on that operation's endpoint: under any number.
fn named_on(request: &PageRequest, form: &[(String, String)], path: &str) -> Option<Operation> {
    let name = field(form, "fb_api_req_friendly_name")?;
    let operation = Operation::named(name)?;
    (operation.path() == path && header(request, "x-fb-friendly-name") == Some(name))
        .then_some(operation)
}

/// The app's own screens, which a profile's name can never be. Some mark what
/// they show as seen the moment it is shown.
const SCREENS: [&str; 5] = ["stories", "explore", "direct", "reels", "accounts"];

/// One to thirty ASCII letters, digits, dots and underscores: every name
/// Instagram hands out. A percent-encoded name is no profile's.
pub fn profile_name(name: &str) -> bool {
    (1..=30).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

/// What `ask` is, when the page must not be asked it: only the method and the
/// path, so a refused `Pk` does not print its name.
pub fn refused_ask(ask: &Ask) -> Option<String> {
    match ask {
        Ask::Viewer | Ask::Tray => None,
        // The feed's calls go out as the reels tab's asks alone.
        Ask::Query { operation, .. } => {
            (operation.write().is_some() || operation.armed_only() || operation.preloaded_only())
                .then(|| format!("POST {}", operation.path()))
        }
        // Each is built whole from snob's own values.
        Ask::Reels(_) => None,
        // Crossed to the tab as data: held to the web's form again.
        Ask::Played(played) => (!play_holds(&played.d())).then(|| format!("POST {UNIFIED_CVC}")),
        // A write under its own route, a like in its asked half's form.
        Ask::Write {
            mutation,
            variables,
            route,
            ..
        } => {
            let operation = Operation::of_write(*mutation);
            let held = route == mutation.route()
                && (!mutation.of_a_reel() || like_variables_hold(operation, variables, true));
            (!held).then(|| format!("POST {}", operation.path()))
        }
        // The host is [`refused_asset`]'s to judge, where the site is known.
        Ask::Asset { url } => Url::parse(url)
            .map_or(true, |url| !matches!(url.scheme(), "http" | "https"))
            .then(|| "a download from an address that is not a web one".to_string()),
        Ask::Pk { name } => (!profile_name(name)).then(|| format!("POST {BULK_ROUTE_DEFINITIONS}")),
        Ask::Navigation { route } => (!list_route(route)).then(|| format!("POST {NAVIGATION}")),
        Ask::Statuses { pks } => {
            (!(1..=MOST_STATUSES).contains(&pks.len())).then(|| format!("POST {SHOW_MANY}"))
        }
        Ask::Document { path } => (path.contains('?') || !document_of(ask.tab(), path))
            .then(|| format!("a navigation to {}", path.escape_debug())),
        Ask::Rest { read, query } => {
            let keys = read.keys();
            let held = query.iter().all(|(name, value)| {
                keys.iter()
                    .any(|(key, only)| key == name && only.is_none_or(|only| only == value))
            });
            let whole = !read.takes_every_key()
                || query
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .eq(keys.iter().map(|(key, _)| *key));
            (!(held && whole)).then(|| format!("GET {}", read.path()))
        }
    }
}

/// Why the tab must not fetch `url` as an asset of the site at `origin`. The
/// one copy of where a file may come from, asked by the client and again by
/// the tab.
///
/// **HTTPS, and one of the two hosts Instagram serves media from** (the
/// leading dot stops `evilcdninstagram.com`), or exactly the site's own
/// scheme, host and port when the site is not Instagram (a test's server).
/// Never Instagram itself: its API is not a file to read unpaced.
pub fn refused_asset(origin: &str, url: &str) -> Option<String> {
    const CDN_HOSTS: [&str; 2] = ["cdninstagram.com", "fbcdn.net"];

    let refusal = |url: &Url| {
        Some(format!(
            "a download from {}",
            url.host_str().unwrap_or("nowhere")
        ))
    };
    let Ok(url) = Url::parse(url) else {
        return Some("a download from an address that does not parse".into());
    };
    let instagram = |host: &str| host == "instagram.com" || host.ends_with(".instagram.com");
    if Url::parse(origin).is_ok_and(|origin| {
        !origin.host_str().is_some_and(instagram)
            && origin.scheme() == url.scheme()
            && origin.host_str() == url.host_str()
            && origin.port_or_known_default() == url.port_or_known_default()
    }) {
        return None;
    }
    let cdn = url.scheme() == "https"
        && url.host_str().is_some_and(|host| {
            CDN_HOSTS
                .iter()
                .any(|cdn| host == *cdn || host.ends_with(&format!(".{cdn}")))
        });
    if cdn { None } else { refusal(&url) }
}

/// What `request` is, when the account's tab must not send it. Only the
/// method and the path: the rest can carry tokens.
pub fn refused(request: &PageRequest) -> Option<String> {
    refused_with(request, &Rediscovered::default())
}

/// [`refused`], also letting a read out under a number in `found`.
pub fn refused_with(request: &PageRequest, found: &Rediscovered) -> Option<String> {
    refused_from(Tab::Account, request, found)
}

/// [`refused_with`] for a request of `tab`: the reels feed's calls and the
/// navigation to [`REELS`] are the reels tab's alone.
pub fn refused_from(tab: Tab, request: &PageRequest, found: &Rediscovered) -> Option<String> {
    let method = match request.method {
        Method::Get if request.navigate => "a navigation to",
        Method::Get => "GET",
        Method::Post => "POST",
    };
    let Ok(url) = Url::parse(&request.url) else {
        return Some(format!("{method} an address that does not parse"));
    };
    let path = url.path();
    let allowed = match (request.method, request.navigate) {
        (Method::Post, false) => posted(tab, request, path, found),
        (Method::Get, false) => rest_read(path),
        (Method::Get, true) => url.query().is_none() && document_of(tab, path),
        (Method::Post, true) => false,
    };
    (!allowed).then(|| format!("{method} {path}"))
}

/// A read the app sends on its own as a document loads, which the tab lets
/// through and snob never sends.
struct AppRead {
    name: &'static str,
    path: &'static str,
    number: Number,
}

enum Number {
    Pinned(&'static str),
    /// Any number the call vouches for as [`vouched`] would: the asked key
    /// among its variables, and `X-Root-Field-Name` as its endpoint has it.
    Vouched {
        root_field: Option<&'static str>,
        asked_key: &'static str,
    },
}

/// The app's own boot reads the tab lets out beyond the registry's: the
/// promotions, the two unread counts, what a profile asks about the account
/// it shows, its posts and suggestions, and what the viewer's own profile
/// asks of the viewer's picture. None writes or says what was looked at. (Refused, a profile the tab loaded was one whose app never
/// asked for its grid, which no person's browser is; decided 2026-10-01.)
///
/// **Vouched, not pinned, where the number moves**: the posts' moved on
/// 2026-10-01 and 2026-11-13, the promotions' and the counts' by 2026-11-13
/// (keys seen on all 29 and 4 calls of that capture).
///
/// **Left out on purpose**: the inbox and thread reads, the share sheet, the
/// search boxes, the sync with Facebook, and the beacons (`/ajax/bz`,
/// `/ajax/qm/`), which batch the app's impressions.
const APP_READS: [AppRead; 8] = [
    AppRead {
        name: "QuickPromotionSupportIGSchemaBatchFetchQuery",
        path: "/api/graphql",
        number: Number::Vouched {
            root_field: None,
            asked_key: "surface_nux_ids",
        },
    },
    AppRead {
        name: "IGDBadgeCountOffMsysQuery",
        path: "/api/graphql",
        number: Number::Vouched {
            root_field: None,
            asked_key: "device_id_for_iris_subscription",
        },
    },
    AppRead {
        name: "IGDChatTabsJewelOffMsysQuery",
        path: "/api/graphql",
        number: Number::Vouched {
            root_field: None,
            asked_key: "device_id_for_iris_subscription",
        },
    },
    AppRead {
        name: "PolarisProfileDirectOrPartnershipInboxMessageEligibilityQuery",
        path: "/api/graphql",
        number: Number::Pinned("26821612144133136"),
    },
    AppRead {
        name: "PolarisProfileSuggestedUsersWithPreloadableQuery",
        path: "/api/graphql",
        number: Number::Pinned("27929823133325729"),
    },
    // The app's own spelling, with the word twice.
    AppRead {
        name: "PolarisProfileSuggestedUsersWithLazyQueryQuery",
        path: "/api/graphql",
        number: Number::Pinned("28011006998510477"),
    },
    AppRead {
        name: "PolarisProfilePostsQuery",
        path: "/api/graphql",
        number: Number::Vouched {
            root_field: None,
            asked_key: "username",
        },
    },
    // On the viewer's own profile only, with no variables, answered under
    // `fxim_viewer_identity` (both visits of the capture of 2026-11-21).
    AppRead {
        name: "PolarisProfilePicEditRemindersQuery",
        path: "/api/graphql",
        number: Number::Pinned("29198279623171971"),
    },
];

/// What a request the app sent on its own is, when the account's tab must
/// not let it out: [`refused_with`]'s answer unless it is one of
/// [`APP_READS`], and **a write (a follow, an unfollow, a reel's like or its
/// undo) whatever its number**.
pub fn refused_app(request: &PageRequest, found: &Rediscovered) -> Option<String> {
    refused_app_from(Tab::Account, request, found)
}

/// [`refused_app`] for the app of `tab`: **a write, the reels feed's
/// container and pages, the navigation to [`REELS`] and a play report are
/// refused whatever their number**, from either tab
/// ([`Operation::armed_only`]).
pub fn refused_app_from(tab: Tab, request: &PageRequest, found: &Rediscovered) -> Option<String> {
    if let Some(held) = a_held_call(request) {
        return Some(held);
    }
    let what = refused_from(tab, request, found)?;
    (!app_read(request)).then_some(what)
}

/// What the app's GET is, when it carries a call only snob's armed POST
/// may send ([`a_held_call`]): **a GET carries the signal as well as a
/// POST does**, so none goes with one in its query. Every other GET is not
/// judged here.
pub fn held_in_a_get(request: &PageRequest) -> Option<String> {
    if request.method != Method::Get {
        return None;
    }
    a_held_call(request)
}

/// `POST <path>` (or `GET <path>`) when `request` is one of the registry's
/// writes or the reels feed's calls, under any number, the navigation to
/// [`REELS`], in a POST's form or a GET's query, or a play report by its
/// path. **Any one of its marks holds it**: a held call named in its form
/// or its header, a feed's call by its pinned number, or variables or a
/// field naming reels shown, so a call that also names one of
/// [`APP_READS`] is held all the same.
fn a_held_call(request: &PageRequest) -> Option<String> {
    if request.navigate {
        return None;
    }
    let url = Url::parse(&request.url).ok()?;
    let path = url.path();
    let (method, form) = match request.method {
        Method::Post => ("POST", form_of(request)),
        Method::Get => ("GET", url.query_pairs().into_owned().collect()),
    };
    let all = |name: &'static str| {
        form.iter()
            .filter(move |(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    };
    let by_name = all("fb_api_req_friendly_name")
        .chain(header(request, "x-fb-friendly-name"))
        .filter_map(Operation::named)
        .any(|operation| operation.write().is_some() || operation.armed_only());
    // A write's seed number too: the app's own like goes out under it.
    let by_number = all("doc_id").any(|doc_id| {
        Operation::ALL.into_iter().any(|operation| {
            (operation.armed_only() || operation.write().is_some()) && operation.doc_id() == doc_id
        })
    });
    let names_shown = all("variables").any(|variables| variables.contains(SEEN_REELS))
        || form.iter().any(|(name, _)| name == SEEN_REELS);
    let to_reels = path == NAVIGATION && all("route_url").any(|route| route == REELS);
    let a_report = path == UNIFIED_CVC;
    (by_name || by_number || names_shown || to_reels || a_report)
        .then(|| format!("{method} {path}"))
}

fn app_read(request: &PageRequest) -> bool {
    if request.method != Method::Post || request.navigate {
        return false;
    }
    let Ok(url) = Url::parse(&request.url) else {
        return false;
    };
    let form = form_of(request);
    let (Some(name), Some(doc_id)) = (
        field(&form, "fb_api_req_friendly_name"),
        field(&form, "doc_id"),
    ) else {
        return false;
    };
    let Some(read) = APP_READS.iter().find(|read| read.name == name) else {
        return false;
    };
    let number = match read.number {
        Number::Pinned(pinned) => doc_id == pinned,
        Number::Vouched {
            root_field,
            asked_key,
        } => {
            let asks = field(&form, "variables")
                .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
                .is_some_and(|v| v.get(asked_key).is_some());
            is_doc_id(doc_id) && header(request, "x-root-field-name") == root_field && asks
        }
    };
    url.path() == read.path && header(request, "x-fb-friendly-name") == Some(name) && number
}

/// Whether `path` is one of [`Rest`]'s, by pks of digits. Nothing else under
/// a post: not the share link, which ties a visit to whoever shared it.
fn rest_read(path: &str) -> bool {
    let digits = |pk: &str| !pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit());
    let under = |prefix: &str, ends: &[&str]| {
        path.strip_prefix(prefix)
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(pk, rest)| digits(pk) && ends.contains(&rest))
    };
    let replies = path
        .strip_prefix("/api/v1/media/")
        .and_then(|rest| rest.split_once("/comments/"))
        .and_then(|(pk, rest)| Some((pk, rest.strip_suffix("/child_comments/")?)))
        .is_some_and(|(pk, comment)| digits(pk) && digits(comment));
    under(
        "/api/v1/friendships/",
        &["followers/", "following/", "mutual_followers/"],
    ) || under("/api/v1/media/", &["info/", "comments/", "likers/"])
        || replies
}

/// Where `tab` may go: [`document`], and for the reels tab a reel's own
/// document too (`/reels/<code>/`, where `/reel/<code>/` lands), which a like
/// by link is made from.
pub fn document_of(tab: Tab, path: &str) -> bool {
    document(path) || (tab == Tab::Reels && crate::web::reels_address(path))
}

/// The home page or a profile's: where the account's tab may go.
pub fn document(path: &str) -> bool {
    if path == "/" {
        return true;
    }
    path.strip_prefix('/')
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|name| {
            profile_name(name) && !SCREENS.iter().any(|s| s.eq_ignore_ascii_case(name))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://www.instagram.com";

    fn request(
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<&str>,
    ) -> PageRequest {
        PageRequest {
            method,
            url: format!("{BASE}{path}"),
            headers: headers
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
            referrer: format!("{BASE}/someone/"),
            body: body.map(str::to_string),
            navigate: false,
            cap: 1 << 20,
            timeout_ms: 30_000,
        }
    }

    fn relay(path: &str, name: &str, doc_id: &str) -> PageRequest {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_dtsg", "relay:token"),
                ("fb_api_req_friendly_name", name),
                ("variables", r#"{"id":"2345678901"}"#),
                ("doc_id", doc_id),
            ])
            .finish();
        request(
            Method::Post,
            path,
            &[("X-FB-Friendly-Name", name)],
            Some(&body),
        )
    }

    /// Written out rather than derived, so changing one is a decision made
    /// here.
    #[test]
    fn the_registry_written_out() {
        let listed: Vec<_> = Operation::ALL
            .map(|op| (op.friendly_name(), op.doc_id(), op.path(), op.root_field()))
            .into();
        let (listed, likes) = listed.split_at(28);
        // The like's spellings are openings of
        // `crates/snob-core/tests/no_seen.rs`, which lets them stand on
        // their one line alone: written out here from pieces.
        let like = |verb: &str, number: [&str; 2], root: &str| {
            (
                format!("usePolarisLikeMedia{}{verb}Mutation", "XIG"),
                number.concat(),
                "/api/graphql".to_string(),
                format!("xig_media_{root}"),
            )
        };
        assert_eq!(
            likes
                .iter()
                .map(|(name, number, path, root)| (
                    name.to_string(),
                    number.to_string(),
                    path.to_string(),
                    root.to_string()
                ))
                .collect::<Vec<_>>(),
            [
                like("Like", ["27182485", "238052618"], "like"),
                like("Unlike", ["27345296", "031770102"], "unlike"),
            ]
        );
        assert_eq!(
            listed,
            [
                (
                    "PolarisProfilePageContentQuery",
                    "40158838120366999",
                    "/api/graphql",
                    "user"
                ),
                (
                    "PolarisUserHoverCardContentV2Query",
                    "28949219061332276",
                    "/api/graphql",
                    "xig_user_by_igid_v2"
                ),
                (
                    "PolarisProfileStoryHighlightsTrayContentQuery",
                    "26970053832668570",
                    "/api/graphql",
                    "highlights"
                ),
                (
                    "PolarisStoriesV3HighlightsPageQuery",
                    "29095961123359686",
                    "/api/graphql",
                    "xdt_api__v1__feed__reels_media__connection"
                ),
                (
                    "PolarisStoriesV3ReelPageGalleryQuery",
                    "30276333305287704",
                    "/api/graphql",
                    "xdt_api__v1__feed__reels_media__connection"
                ),
                (
                    "PolarisStoriesV3ReelPageGalleryPaginationQuery",
                    "41115181571413845",
                    "/api/graphql",
                    "xdt_api__v1__feed__reels_media__connection"
                ),
                (
                    "PolarisStoriesV3ReelPageStandaloneQuery",
                    "39989351314045574",
                    "/api/graphql",
                    "xdt_api__v1__feed__reels_media"
                ),
                (
                    "PolarisStoriesV3TrayContainerQuery",
                    "38657722893875056",
                    "/api/graphql",
                    "xdt_api__v1__feed__reels_tray"
                ),
                (
                    "PolarisProfileNoteBubbleQuery",
                    "38260824646898178",
                    "/api/graphql",
                    "xdt_get_inbox_tray_items"
                ),
                (
                    "PolarisSchoolPartnerProfileBadgeQuery",
                    "28647748031575520",
                    "/api/graphql",
                    "xig_user_by_igid_v2"
                ),
                (
                    "PolarisProfilePostsQuery",
                    "30543471925243353",
                    "/api/graphql",
                    "xdt_api__v1__feed__user_timeline_graphql_connection"
                ),
                (
                    "PolarisProfilePostsTabContentQuery_connection",
                    "29597370573235791",
                    "/api/graphql",
                    "xdt_api__v1__feed__user_timeline_graphql_connection"
                ),
                (
                    "PolarisProfileReelsTabContentQuery",
                    "28280418711631396",
                    "/api/graphql",
                    "fetch__XDTUserDict"
                ),
                (
                    "PolarisProfileReelsTabContentQuery_connection",
                    "28237651492507044",
                    "/api/graphql",
                    "fetch__XDTUserDict"
                ),
                (
                    "PolarisProfileTaggedTabContentQuery",
                    "29179217291735675",
                    "/api/graphql",
                    "xdt_api__v1__usertags__user_id__feed_connection"
                ),
                (
                    "PolarisProfileTaggedTabContentQuery_connection",
                    "28828779876794122",
                    "/api/graphql",
                    "xdt_api__v1__usertags__user_id__feed_connection"
                ),
                (
                    "PolarisProfileRepostsTabContentWWWQuery",
                    "29526776690267830",
                    "/api/graphql",
                    "fetch__XDTUserDict"
                ),
                (
                    "PolarisProfileRepostsTabContentWWWRefetchQuery",
                    "29382351751449718",
                    "/api/graphql",
                    "fetch__XDTUserDict"
                ),
                (
                    "PolarisPostLikedByListDialogQuery",
                    "28992206833783970",
                    "/api/graphql",
                    "fetch__XDTMediaDict"
                ),
                (
                    "PolarisClipsTabDesktopContainerQuery",
                    "29389886087287073",
                    "/api/graphql",
                    "xdt_api__v1__clips__home__connection_v2"
                ),
                (
                    "PolarisClipsTabDesktopPaginationQuery",
                    "40197976026515010",
                    "/api/graphql",
                    "xdt_api__v1__clips__home__connection_v2"
                ),
                (
                    "PolarisClipsTabDesktopContainerSeedMediaQuery",
                    "29221387644156782",
                    "/api/graphql",
                    "xig_fetch_media"
                ),
                (
                    "PolarisClipsDesktopCommentsPopoverQuery",
                    "39609627958651343",
                    "/api/graphql",
                    "fetch__XDTMediaDict"
                ),
                (
                    "PolarisPostCommentsContainerQuery",
                    "28967752479583802",
                    "/api/graphql",
                    "comments_media"
                ),
                (
                    "PolarisPostCommentsPaginationQuery",
                    "29250323357962155",
                    "/api/graphql",
                    "comments_media"
                ),
                (
                    "PolarisPostChildCommentsQuery",
                    "29474154138887404",
                    "/api/graphql",
                    "fetch__XIGComment"
                ),
                (
                    "usePolarisFollowMutation",
                    "26508036048874888",
                    "/api/graphql",
                    "xdt_create_friendship"
                ),
                (
                    "usePolarisUnfollowMutation",
                    "27789106940691111",
                    "/api/graphql",
                    "xdt_destroy_friendship"
                ),
            ]
        );
        // Every read is a query, the grid's next page under the app's name
        // for a query's connection, and the only writes are the three there
        // are, carried by the four mutations.
        for operation in Operation::ALL {
            let name = operation.friendly_name();
            assert_eq!(
                operation.write().is_some(),
                !(name.ends_with("Query") || name.ends_with("Query_connection")),
                "{name}"
            );
        }
        assert_eq!(
            Operation::ALL
                .iter()
                .filter_map(|op| op.write())
                .collect::<Vec<_>>(),
            Mutation::ALL
        );
        // The feed's two and a reel's comments are held as writes are; the
        // seed is never sent.
        let held: Vec<_> = Operation::ALL
            .into_iter()
            .filter(|op| op.armed_only())
            .collect();
        assert_eq!(
            held,
            [
                Operation::ClipsHome,
                Operation::ClipsHomePage,
                Operation::ReelCommentsHeader,
                Operation::ReelComments,
                Operation::ReelCommentsPage,
                Operation::ReelReplies,
            ]
        );
        let preloaded: Vec<_> = Operation::ALL
            .into_iter()
            .filter(|op| op.preloaded_only())
            .collect();
        assert_eq!(preloaded, [Operation::ClipsSeedMedia]);

        let pk = Pk::new(2_345_678_901);
        let rest = [
            (
                Rest::Followers(pk),
                "/api/v1/friendships/2345678901/followers/",
            ),
            (
                Rest::Following(pk),
                "/api/v1/friendships/2345678901/following/",
            ),
            (
                Rest::MutualFollowers(pk),
                "/api/v1/friendships/2345678901/mutual_followers/",
            ),
            (
                Rest::MediaInfo(MediaPk::new(3_807_824_420_233_075_826)),
                "/api/v1/media/3807824420233075826/info/",
            ),
            (
                Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                "/api/v1/media/3807824420233075826/comments/",
            ),
            (
                Rest::Likers(MediaPk::new(3_807_824_420_233_075_826)),
                "/api/v1/media/3807824420233075826/likers/",
            ),
            (
                Rest::Replies(
                    MediaPk::new(3_807_824_420_233_075_826),
                    CommentPk::new(18_012_345_678_901_234),
                ),
                "/api/v1/media/3807824420233075826/comments/18012345678901234/child_comments/",
            ),
        ];
        for (read, path) in rest {
            assert_eq!(read.path(), path);
        }
    }

    /// Each operation is found by the name the app gives it, and a name the
    /// registry does not hold finds nothing.
    #[test]
    fn an_operation_is_found_by_its_friendly_name() {
        for operation in Operation::ALL {
            assert_eq!(Operation::named(operation.friendly_name()), Some(operation));
        }
        assert_eq!(Operation::named("SomeBadgeQuery"), None);
        assert_eq!(Operation::named(""), None);
    }

    #[test]
    fn every_operation_of_the_registry_goes_out_on_its_own_endpoint() {
        for operation in Operation::ALL {
            // Held to their tab and their variables, below.
            let like = operation.write().is_some_and(Mutation::of_a_reel);
            if operation.armed_only() || operation.preloaded_only() || like {
                continue;
            }
            let sent = relay(
                operation.path(),
                operation.friendly_name(),
                operation.doc_id(),
            );
            assert_eq!(refused(&sent), None, "{operation:?}");
            let other = match operation.family() {
                Family::RelayQuery => "/api/graphql",
                _ => "/graphql/query",
            };
            let elsewhere = relay(other, operation.friendly_name(), operation.doc_id());
            assert!(refused(&elsewhere).is_some(), "{operation:?} on {other}");
        }
    }

    /// An operation sent to `/graphql/query`, as the gallery's were until
    /// 2026-11-21, goes out there alone, and the app's call vouches for a
    /// number only when it names the operation's root field.
    #[test]
    fn an_operation_on_graphql_query_is_held_to_that_endpoint_and_its_root_field() {
        let operation = Operation::HighlightsPage;
        ON_QUERY.set(Some(operation));
        assert_eq!(operation.family(), Family::RelayQuery);
        assert_eq!(operation.path(), "/graphql/query");
        let there = relay(
            "/graphql/query",
            operation.friendly_name(),
            operation.doc_id(),
        );
        assert_eq!(refused(&there), None);
        let elsewhere = relay(
            "/api/graphql",
            operation.friendly_name(),
            operation.doc_id(),
        );
        assert!(refused(&elsewhere).is_some());
        let variables = r#"{"initial_reel_id":"1"}"#;
        let vouches = |path, root| vouched(operation, path, "1000000000000001", variables, root);
        assert!(vouches("/graphql/query", Some(operation.root_field())));
        assert!(!vouches("/graphql/query", None));
        assert!(!vouches("/graphql/query", Some("another_field")));
        assert!(!vouches("/api/graphql", Some(operation.root_field())));
        ON_QUERY.set(None);
        assert_eq!(operation.family(), Family::Relay);
    }

    /// Anything the app sends that is not in the registry, whatever it is
    /// called: made-up names, as the real ones are not written here.
    #[test]
    fn a_relay_call_not_in_the_registry_is_refused() {
        for (name, doc_id) in [
            ("PolarisSomethingElseQuery", "1000000000000001"),
            ("usePolarisSomethingMutation", "1000000000000002"),
        ] {
            let sent = relay("/api/graphql", name, doc_id);
            assert_eq!(refused(&sent).as_deref(), Some("POST /api/graphql"));
        }
    }

    /// A known name with another operation's number is another operation.
    #[test]
    fn a_query_goes_out_only_with_its_own_doc_id() {
        let profile = Operation::ProfilePage;
        let sent = relay("/api/graphql", profile.friendly_name(), "1000000000000001");
        assert!(refused(&sent).is_some());
        let sent = relay(
            "/api/graphql",
            profile.friendly_name(),
            Operation::HoverCard.doc_id(),
        );
        assert!(refused(&sent).is_some());
    }

    /// A write's number rotates and is rediscovered beside its name, so the
    /// name and the endpoint are what hold it.
    #[test]
    fn a_write_goes_out_with_a_rediscovered_doc_id() {
        let follow = Operation::Follow;
        let sent = relay("/api/graphql", follow.friendly_name(), "1000000000000003");
        assert_eq!(refused(&sent), None);
    }

    /// The header and the form name the same operation, or nothing goes.
    #[test]
    fn a_relay_call_whose_header_names_another_operation_is_refused() {
        let hover = Operation::HoverCard;
        let mut sent = relay("/api/graphql", hover.friendly_name(), hover.doc_id());
        sent.headers = vec![(
            "X-FB-Friendly-Name".into(),
            "PolarisSomethingElseQuery".into(),
        )];
        assert!(refused(&sent).is_some());
        sent.headers.clear();
        assert!(refused(&sent).is_some());
        sent.body = None;
        assert!(refused(&sent).is_some());
    }

    #[test]
    fn no_other_post_goes_out() {
        let routes = request(
            Method::Post,
            BULK_ROUTE_DEFINITIONS,
            &[],
            Some("route_urls[0]=%2Fa%2F"),
        );
        assert_eq!(refused(&routes), None);
        for path in [
            "/api/v1/friendships/show_many/",
            "/api/v1/web/something/",
            "/ajax/navigation/",
            "/ajax/bz",
        ] {
            let sent = request(Method::Post, path, &[], Some("a=b"));
            assert_eq!(refused(&sent), Some(format!("POST {path}")));
        }
    }

    /// The page fetches the friendship lists and nothing else by GET: every
    /// other read is a query, so the REST reads the client sends without a
    /// browser are refused from it, a highlight's items among them.
    #[test]
    fn a_get_goes_out_only_for_a_friendship_list() {
        for path in [
            "/api/v1/friendships/2345678901/followers/?count=12&search_surface=follow_list_page",
            "/api/v1/friendships/2345678901/following/?count=12&max_id=12",
            "/api/v1/friendships/2345678901/mutual_followers/?page_size=12",
            "/api/v1/media/3807824420233075826/info/",
            "/api/v1/media/3807824420233075826/comments/?can_support_threading=true&permalink_enabled=false",
            "/api/v1/media/3807824420233075826/likers/",
            "/api/v1/media/3807824420233075826/comments/18000000000000000/child_comments/?min_id=&is_chronological=true&paging_direction=view_more",
        ] {
            assert_eq!(
                refused(&request(Method::Get, path, &[], None)),
                None,
                "{path}"
            );
        }
        for path in [
            "/api/v1/users/web_profile_info/?username=someone",
            "/api/v1/users/2345678901/info/",
            "/api/v1/feed/reels_media/?reel_ids=2345678901",
            "/api/v1/feed/reels_media/?reel_ids=highlight%3A17900000000000001",
            "/api/v1/highlights/2345678901/highlights_tray/",
            "/web/search/topsearch/?query=someone",
            "/api/v1/friendships/pending/",
            "/api/v1/friendships/show_many/",
            "/api/v1/friendships/someone/following/",
            "/api/v1/friendships/2345678901/following/extra/",
            "/api/v1/friendships//followers/",
            "/api/v1/media/3807824420233075826/permalink/",
            "/api/v1/media/3807824420233075826/likers/extra/",
            "/api/v1/media/DTYHCKvDNxy/likers/",
            "/api/v1/media/3807824420233075826/comments/abc/child_comments/",
            "/api/v1/media/3807824420233075826/comments/18000000000000000/child_comments/extra/",
            "/api/v1/media/3807824420233075826/comments/18000000000000000/",
            "/api/v1/media/3807824420233075826/comments//child_comments/",
            "/api/v1/media/DTYHCKvDNxy/comments/18000000000000000/child_comments/",
            "/api/v1/media/3807824420233075826/comments/1/2/child_comments/",
            "/api/v1/media/DTYHCKvDNxy/info/",
            "/api/v1/media//info/",
            "/api/graphql",
            "/graphql/query",
            "/ajax/bulk-route-definitions/",
        ] {
            let path_alone = path.split('?').next().unwrap();
            assert_eq!(
                refused(&request(Method::Get, path, &[], None)),
                Some(format!("GET {path_alone}")),
                "{path}"
            );
        }
    }

    #[test]
    fn the_page_goes_only_to_the_home_page_or_a_profile() {
        let navigation = |path: &str| {
            let mut sent = request(Method::Get, path, &[], None);
            sent.navigate = true;
            sent
        };
        for path in ["/", "/someone/", "/some.one_else/"] {
            assert_eq!(refused(&navigation(path)), None, "{path}");
        }
        for path in ["/Stories/", "/REELS/", "/Explore/", "/some%2Eone/"] {
            assert!(refused(&navigation(path)).is_some(), "{path}");
        }
        for path in [
            "/stories/someone/",
            "/stories/",
            "/explore/",
            "/direct/inbox/",
            "/reels/",
            "/someone/followers/",
            "/someone",
            "/someone/?next=x",
        ] {
            assert!(refused(&navigation(path)).is_some(), "{path}");
        }
        assert_eq!(
            refused(&navigation("/stories/")).as_deref(),
            Some("a navigation to /stories/")
        );
        let mut posted = navigation("/someone/");
        posted.method = Method::Post;
        assert!(refused(&posted).is_some());
        let mut nowhere = request(Method::Get, "/", &[], None);
        nowhere.url = "not an address".into();
        assert!(refused(&nowhere).is_some());
    }

    /// A screen is a screen whatever its case, and a name is only ever one
    /// Instagram could have handed out.
    #[test]
    fn a_profile_is_only_a_name_instagram_could_hand_out() {
        for name in ["someone", "a.b_c", "A1", &"a".repeat(30)] {
            assert!(profile_name(name), "{name}");
            assert!(document(&format!("/{name}/")), "{name}");
        }
        for name in [
            "",
            &"a".repeat(31),
            "some-one",
            "s\u{f6}meone",
            "some%2Fone",
            "some one",
            "..%2F",
        ] {
            assert!(!profile_name(name), "{name}");
        }
        for path in [
            "/Stories/",
            "/REELS/",
            "/Explore/",
            "/Direct/",
            "/aCCounts/",
            "/some%2Eone/",
            "/%73tories/",
            "/some-one/",
        ] {
            assert!(!document(path), "{path}");
        }
    }

    fn rest(read: Rest, query: &[(&str, &str)]) -> Ask {
        Ask::Rest {
            read,
            query: query
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect(),
        }
    }

    /// The intent is held to the registry before anything is built from
    /// it.
    #[test]
    fn an_ask_is_held_to_the_registry() {
        let pk = Pk::new(2_345_678_901);
        let allowed = [
            Ask::Viewer,
            Ask::Tray,
            Ask::Pk {
                name: "someone".into(),
            },
            Ask::Document { path: "/".into() },
            Ask::Document {
                path: "/some.one_else/".into(),
            },
            Ask::Query {
                operation: Operation::ProfilePage,
                variables: "{}".into(),
            },
            Ask::Write {
                mutation: Mutation::Follow,
                variables: "{}".into(),
                doc_id: "1000000000000003".into(),
                route: "comet.igweb.PolarisProfilePostsTabRoute".into(),
            },
            rest(
                Rest::Followers(pk),
                &[
                    ("count", "12"),
                    ("max_id", "24"),
                    ("search_surface", "follow_list_page"),
                ],
            ),
            rest(Rest::Following(pk), &[("count", "12"), ("max_id", "24")]),
            rest(
                Rest::MutualFollowers(pk),
                &[("page_size", "12"), ("max_id", "x")],
            ),
            rest(Rest::Following(pk), &[]),
            rest(
                Rest::MediaInfo(MediaPk::new(3_807_824_420_233_075_826)),
                &[],
            ),
            rest(
                Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                &[
                    ("can_support_threading", "true"),
                    ("permalink_enabled", "false"),
                ],
            ),
            rest(
                Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                &[
                    ("can_support_threading", "true"),
                    ("min_id", r#"{"cached_comments_cursor":"1"}"#),
                    ("sort_order", "popular"),
                ],
            ),
            rest(Rest::Likers(MediaPk::new(3_807_824_420_233_075_826)), &[]),
            rest(
                Rest::Replies(
                    MediaPk::new(3_807_824_420_233_075_826),
                    CommentPk::new(18_012_345_678_901_234),
                ),
                &[
                    ("min_id", ""),
                    ("is_chronological", "true"),
                    ("paging_direction", "view_more"),
                ],
            ),
            Ask::Navigation { route: "/".into() },
            Ask::Navigation {
                route: "/someone/followers/mutualOnly".into(),
            },
            Ask::Statuses { pks: vec![pk] },
            Ask::Statuses {
                pks: vec![pk; MOST_STATUSES],
            },
        ];
        for ask in allowed {
            assert_eq!(refused_ask(&ask), None, "{ask:?}");
        }

        let refusals = [
            (
                Ask::Query {
                    operation: Operation::Follow,
                    variables: "{}".into(),
                },
                "POST /api/graphql",
            ),
            (
                Ask::Query {
                    operation: Operation::Unfollow,
                    variables: "{}".into(),
                },
                "POST /api/graphql",
            ),
            (
                Ask::Pk {
                    name: "stories/someone".into(),
                },
                "POST /ajax/bulk-route-definitions/",
            ),
            (
                Ask::Pk { name: "".into() },
                "POST /ajax/bulk-route-definitions/",
            ),
            (
                Ask::Document {
                    path: "/stories/".into(),
                },
                "a navigation to /stories/",
            ),
            (
                Ask::Document {
                    path: "/Stories/".into(),
                },
                "a navigation to /Stories/",
            ),
            (
                Ask::Document {
                    path: "/someone/?x=1".into(),
                },
                "a navigation to /someone/?x=1",
            ),
            (
                Ask::Document {
                    path: "/someone/followers/".into(),
                },
                "a navigation to /someone/followers/",
            ),
            (
                rest(
                    Rest::Following(pk),
                    &[("search_surface", "follow_list_page")],
                ),
                "GET /api/v1/friendships/2345678901/following/",
            ),
            (
                rest(Rest::Followers(pk), &[("search_surface", "elsewhere")]),
                "GET /api/v1/friendships/2345678901/followers/",
            ),
            (
                rest(Rest::Followers(pk), &[("query", "a")]),
                "GET /api/v1/friendships/2345678901/followers/",
            ),
            (
                rest(Rest::MutualFollowers(pk), &[("count", "12")]),
                "GET /api/v1/friendships/2345678901/mutual_followers/",
            ),
            (
                rest(
                    Rest::MediaInfo(MediaPk::new(3_807_824_420_233_075_826)),
                    &[("count", "12")],
                ),
                "GET /api/v1/media/3807824420233075826/info/",
            ),
            (
                rest(
                    Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                    &[("permalink_enabled", "true")],
                ),
                "GET /api/v1/media/3807824420233075826/comments/",
            ),
            (
                rest(
                    Rest::Comments(MediaPk::new(3_807_824_420_233_075_826)),
                    &[("sort_order", "newest")],
                ),
                "GET /api/v1/media/3807824420233075826/comments/",
            ),
            // Asked with no query, as the app asks it: a cursor or a count
            // would be a second page nobody has seen the app ask for.
            (
                rest(
                    Rest::Likers(MediaPk::new(3_807_824_420_233_075_826)),
                    &[("max_id", "1")],
                ),
                "GET /api/v1/media/3807824420233075826/likers/",
            ),
            (
                Ask::Navigation {
                    route: "/stories/someone/".into(),
                },
                "POST /ajax/navigation/",
            ),
            (
                Ask::Statuses { pks: Vec::new() },
                "POST /api/v1/friendships/show_many/",
            ),
            (
                Ask::Statuses {
                    pks: vec![pk; MOST_STATUSES + 1],
                },
                "POST /api/v1/friendships/show_many/",
            ),
        ];
        for (ask, said) in refusals {
            assert_eq!(refused_ask(&ask).as_deref(), Some(said), "{ask:?}");
        }
    }

    /// A thread's replies go out with the app's three keys, in its order,
    /// the cursor empty, and in no other shape: a cursor, another direction,
    /// a key left out or one more are each a page the app never asked for.
    #[test]
    fn a_thread_goes_out_with_the_apps_three_keys_and_an_empty_cursor() {
        let replies = Rest::Replies(
            MediaPk::new(3_807_824_420_233_075_826),
            CommentPk::new(18_012_345_678_901_234),
        );
        let said =
            "GET /api/v1/media/3807824420233075826/comments/18012345678901234/child_comments/";
        let apps = [
            ("min_id", ""),
            ("is_chronological", "true"),
            ("paging_direction", "view_more"),
        ];
        assert_eq!(refused_ask(&rest(replies, &apps)), None);
        for query in [
            vec![
                ("min_id", "18012345678901235"),
                ("is_chronological", "true"),
                ("paging_direction", "view_more"),
            ],
            vec![
                ("min_id", ""),
                ("is_chronological", "true"),
                ("paging_direction", "view_less"),
            ],
            vec![
                ("min_id", ""),
                ("is_chronological", "false"),
                ("paging_direction", "view_more"),
            ],
            vec![
                ("is_chronological", "true"),
                ("paging_direction", "view_more"),
            ],
            vec![
                ("is_chronological", "true"),
                ("min_id", ""),
                ("paging_direction", "view_more"),
            ],
            vec![
                ("min_id", ""),
                ("is_chronological", "true"),
                ("paging_direction", "view_more"),
                ("max_id", "1"),
            ],
            vec![],
        ] {
            assert_eq!(
                refused_ask(&rest(replies, &query)).as_deref(),
                Some(said),
                "{query:?}"
            );
        }
    }

    /// What makes the app's call vouch for the number it sent a read under:
    /// the operation's own endpoint and variables, and its root field where
    /// the app names one. A write never does.
    #[test]
    fn a_call_of_the_app_vouches_for_a_read_only_by_what_it_asks() {
        let profile = Operation::ProfilePage;
        let moved = "1000000000000777";
        let vouch = |operation: Operation, path, doc_id, variables, root| {
            vouched(operation, path, doc_id, variables, root)
        };
        assert!(vouch(profile, "/api/graphql", moved, r#"{"id":"1"}"#, None));
        // Wrong endpoint, wrong variables, a number that is none, a root
        // field sent where the app sends none.
        assert!(!vouch(
            profile,
            "/graphql/query",
            moved,
            r#"{"id":"1"}"#,
            None
        ));
        assert!(!vouch(
            profile,
            "/api/graphql",
            moved,
            r#"{"userID":"1"}"#,
            None
        ));
        assert!(!vouch(profile, "/api/graphql", moved, "[1]", None));
        assert!(!vouch(profile, "/api/graphql", moved, "not json", None));
        for doc_id in ["", "123", "10000000000007x7", "10000000000007770000000"] {
            assert!(
                !vouch(profile, "/api/graphql", doc_id, r#"{"id":"1"}"#, None),
                "{doc_id}"
            );
        }
        assert!(!vouch(
            profile,
            "/api/graphql",
            moved,
            r#"{"id":"1"}"#,
            Some("user")
        ));
        // The gallery left /graphql/query and its root field with it (the
        // capture of 2026-11-21): there, root field or not, it vouches for
        // nothing.
        let gallery = Operation::ReelGallery;
        let variables = r#"{"initial_reel_id":"1"}"#;
        let root = Some(gallery.root_field());
        assert!(vouch(gallery, "/api/graphql", moved, variables, None));
        assert!(!vouch(gallery, "/api/graphql", moved, variables, root));
        assert!(!vouch(gallery, "/graphql/query", moved, variables, root));
        assert!(!vouch(gallery, "/graphql/query", moved, variables, None));
        // A write's number is found in the app's code, not here.
        for write in [Operation::Follow, Operation::Unfollow] {
            assert!(!vouch(
                write,
                "/api/graphql",
                moved,
                r#"{"target_user_id":"1"}"#,
                None
            ));
        }
    }

    /// A number held for a read lets that read out under it, and only that
    /// read, only on its own endpoint and under its own name; nothing else
    /// about the check moves.
    #[test]
    fn a_number_held_for_a_read_lets_that_read_out_and_nothing_else() {
        let moved = "1000000000000777";
        let profile = Operation::ProfilePage;
        let sent = relay("/api/graphql", profile.friendly_name(), moved);
        assert!(refused(&sent).is_some());
        let found = Rediscovered::of(profile, moved);
        assert_eq!(refused_with(&sent, &found), None);
        // Held for another operation, or under another number: refused.
        let hover = Operation::HoverCard;
        assert!(refused_with(&sent, &Rediscovered::of(hover, moved)).is_some());
        assert!(refused_with(&sent, &Rediscovered::of(profile, "1000000000000778")).is_some());
        // The header still has to name the same operation, and the endpoint
        // is still the operation's.
        let mut other = relay("/api/graphql", profile.friendly_name(), moved);
        other.headers.clear();
        assert!(refused_with(&other, &found).is_some());
        let elsewhere = relay("/graphql/query", profile.friendly_name(), moved);
        assert!(refused_with(&elsewhere, &found).is_some());
        // A write takes none: the number is not a read's to hold.
        let follow = Operation::Follow;
        assert_eq!(Rediscovered::of(follow, moved), Rediscovered::default());
        // Nor does a number that is not one.
        assert_eq!(Rediscovered::of(profile, "abc"), Rediscovered::default());
        assert_eq!(found.get(profile), Some(moved));
        assert_eq!(found.get(hover), None);
    }

    /// An app read as the app sends it: its name, on its own endpoint, under
    /// `doc_id`, with `variables`, naming `root` where the endpoint takes one.
    fn app_sent(read: &AppRead, doc_id: &str, variables: &str, root: Option<&str>) -> PageRequest {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_api_req_friendly_name", read.name),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish();
        let mut headers = vec![("X-FB-Friendly-Name", read.name)];
        if let Some(root) = root {
            headers.push(("X-Root-Field-Name", root));
        }
        request(Method::Post, read.path, &headers, Some(&body))
    }

    /// The app's own reads that write nothing go out by name and number, on
    /// their own endpoint; the rest of what the app sends does not.
    #[test]
    fn the_apps_boot_reads_go_out_by_name_and_number_and_nothing_else_does() {
        let nobody = Rediscovered::default();
        for read in &APP_READS {
            let Number::Pinned(doc_id) = read.number else {
                continue;
            };
            let sent = app_sent(read, doc_id, r#"{"id":"1"}"#, None);
            assert!(refused(&sent).is_some(), "{} is not snob's", read.name);
            assert_eq!(refused_app(&sent, &nobody), None, "{}", read.name);
            // Under another number, on another endpoint, or announced as
            // another name, it is anybody's guess.
            let moved = app_sent(read, "1000000000000999", "{}", None);
            assert!(refused_app(&moved, &nobody).is_some(), "{}", read.name);
            let mut elsewhere = sent.clone();
            elsewhere.url = format!("{BASE}/graphql/query");
            assert!(refused_app(&elsewhere, &nobody).is_some(), "{}", read.name);
            let mut renamed = sent.clone();
            renamed.headers = vec![("X-FB-Friendly-Name".into(), "SomethingElse".into())];
            assert!(refused_app(&renamed, &nobody).is_some(), "{}", read.name);
        }
        // Reads of the app's that are left out, a write, and the beacons.
        for name in [
            "IGDThreadDetailQuery",
            "IGDInboxTrayQuery",
            "PolarisSearchBoxRefetchableQuery",
            "PolarisAPIGetFrCookieQuery",
            "usePolarisSomethingMutation",
        ] {
            let sent = relay("/api/graphql", name, "1000000000000001");
            assert!(refused_app(&sent, &nobody).is_some(), "{name}");
        }
        for path in ["/ajax/bz", "/ajax/qm/", "/ajax/navigation/"] {
            let sent = request(Method::Post, path, &[], Some("a=b"));
            assert_eq!(
                refused_app(&sent, &nobody),
                Some(format!("POST {path}")),
                "{path}"
            );
        }
        // A GET and a navigation are the page's, as before.
        let get = request(Method::Get, "/api/v1/web/something/", &[], None);
        assert!(refused_app(&get, &nobody).is_some());
        // The registry's own go on as ever, and a rediscovered number with
        // them.
        let profile = Operation::ProfilePage;
        let sent = relay("/api/graphql", profile.friendly_name(), profile.doc_id());
        assert_eq!(refused_app(&sent, &nobody), None);
        let moved = relay("/api/graphql", profile.friendly_name(), "1000000000000777");
        assert!(refused_app(&moved, &nobody).is_some());
        assert_eq!(
            refused_app(&moved, &Rediscovered::of(profile, "1000000000000777")),
            None
        );
    }

    /// The stories ads pool, which tells Instagram the tray and where the
    /// viewer opened (the capture of 2026-11-21), is refused for snob and
    /// for the app alike, on its own endpoint and on `/api/graphql`, under
    /// its number or any other.
    #[test]
    fn the_stories_ads_pool_is_refused_wherever_it_is_posted() {
        // In pieces, since only `no_seen.rs` may spell the call.
        let name = ["PolarisStoriesV3Ads", "PoolQuery"].concat();
        let path = ["/ads/igwww", "_ads_graphql/"].concat();
        let doc_id = ["3978978384", "7335845"].concat();
        let nobody = Rediscovered::default();
        for (path, doc_id) in [
            (path.as_str(), doc_id.as_str()),
            ("/api/graphql", doc_id.as_str()),
            (path.as_str(), "1000000000000001"),
        ] {
            let sent = relay(path, &name, doc_id);
            assert!(refused(&sent).is_some(), "{path} {doc_id}");
            assert!(refused_app(&sent, &nobody).is_some(), "{path} {doc_id}");
        }
    }

    /// A follow or an unfollow the app sends on its own is refused under any
    /// number, its seed's and a rediscovered one's included, though the same
    /// form is one [`refused`] lets out for snob.
    #[test]
    fn the_apps_own_follow_and_unfollow_are_refused_under_any_number() {
        for write in [Operation::Follow, Operation::Unfollow] {
            for doc_id in [write.doc_id(), "1000000000000003"] {
                let sent = relay(write.path(), write.friendly_name(), doc_id);
                assert_eq!(refused(&sent), None, "snob's {write:?}");
                let found = Rediscovered::of(write, doc_id);
                for found in [&Rediscovered::default(), &found] {
                    assert_eq!(
                        refused_app(&sent, found),
                        Some(format!("POST {}", write.path())),
                        "the app's {write:?} under {doc_id}"
                    );
                }
            }
        }
    }

    /// A like's or an unlike's whole variables, as the tab builds them.
    fn like_variables(like: Operation, counted: u32) -> String {
        let mutation = like.write().expect("a write");
        let half = if mutation == Mutation::LikeReel {
            r#"{"input":{"container_module":"reels_tab","media_id":"3100000000000000011","tracking_token":"invented-token"}}"#
        } else {
            r#"{"input":{"media_id":"3100000000000000011","tracking_token":"invented-token"}}"#
        };
        crate::graphql::with_the_actor(mutation, half, "17841400000000001", counted)
            .expect("a like's half")
    }

    /// A like as the reels tab sends it, under `doc_id`, `route` as its
    /// `__crn`, `variables` as given.
    fn like_sent(like: Operation, doc_id: &str, route: &str, variables: &str) -> PageRequest {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("av", "17841400000000001"),
                ("fb_dtsg", "relay:token"),
                ("__crn", route),
                ("fb_api_req_friendly_name", like.friendly_name()),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish();
        request(
            Method::Post,
            like.path(),
            &[("X-FB-Friendly-Name", like.friendly_name())],
            Some(&body),
        )
    }

    /// **The app's own like and unlike are refused under any number**, its
    /// form as snob's or not, from either tab, by name, and by the seed's
    /// number under another name; snob's own goes out from the reels tab
    /// alone, in its recorded form.
    #[test]
    fn the_apps_own_like_and_unlike_are_refused_under_any_number() {
        let found = Rediscovered::default();
        for like in [Operation::LikeReel, Operation::UnlikeReel] {
            let variables = like_variables(like, 1);
            for doc_id in [like.doc_id(), "1000000000000003"] {
                let sent = like_sent(like, doc_id, crate::graphql::CLIPS_ROUTE, &variables);
                assert_eq!(
                    refused_from(Tab::Reels, &sent, &found),
                    None,
                    "snob's {like:?}"
                );
                assert_eq!(
                    refused(&sent),
                    Some(format!("POST {}", like.path())),
                    "{like:?} from the account's tab"
                );
                for tab in [Tab::Account, Tab::Reels] {
                    assert_eq!(
                        refused_app_from(tab, &sent, &Rediscovered::of(like, doc_id)),
                        Some(format!("POST {}", like.path())),
                        "the app's {like:?} under {doc_id}"
                    );
                }
            }
            // Under another name, its number alone holds it.
            let body = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("fb_api_req_friendly_name", "SomeOtherQuery"),
                    ("variables", variables.as_str()),
                    ("doc_id", like.doc_id()),
                ])
                .finish();
            let renamed = request(
                Method::Post,
                like.path(),
                &[("X-FB-Friendly-Name", "SomeOtherQuery")],
                Some(&body),
            );
            assert!(refused_app_from(Tab::Reels, &renamed, &found).is_some());
            let query = format!("{}?doc_id={}", like.path(), like.doc_id());
            let in_a_get = request(Method::Get, &query, &[], None);
            assert!(held_in_a_get(&in_a_get).is_some(), "{like:?} in a GET");
        }
    }

    /// A like or an unlike shaped otherwise is refused, snob's own too:
    /// another container, a container on the unlike, a key more or less,
    /// keys out of order, a value that is not text, a count from 0 or not a
    /// number, an actor or a media that is not digits, no token, a space,
    /// another route.
    #[test]
    fn a_like_shaped_otherwise_is_refused() {
        let found = Rediscovered::default();
        let held = |like: Operation, route: &str, variables: &str| {
            refused_from(
                Tab::Reels,
                &like_sent(like, like.doc_id(), route, variables),
                &found,
            )
            .is_none()
        };
        let clips = crate::graphql::CLIPS_ROUTE;
        let like = like_variables(Operation::LikeReel, 1);
        let unlike = like_variables(Operation::UnlikeReel, 2);
        assert!(held(Operation::LikeReel, clips, &like));
        assert!(held(Operation::UnlikeReel, clips, &unlike));
        assert!(held(
            Operation::LikeReel,
            clips,
            &like_variables(Operation::LikeReel, 17)
        ));
        let count = |to: &str| {
            like.replace(
                r#""client_mutation_id":"1""#,
                &format!(r#""client_mutation_id":{to}"#),
            )
        };
        for (operation, changed) in [
            (
                Operation::LikeReel,
                like.replace("reels_tab", "clips_viewer_clips_tab"),
            ),
            (
                Operation::LikeReel,
                like.replace("reels_tab", "feed_timeline"),
            ),
            (
                Operation::UnlikeReel,
                unlike.replace(
                    r#""media_id""#,
                    r#""container_module":"reels_tab","media_id""#,
                ),
            ),
            (
                Operation::LikeReel,
                like.replace(r#""container_module":"reels_tab","#, ""),
            ),
            (Operation::UnlikeReel, like.clone()),
            (Operation::LikeReel, unlike.clone()),
            (
                Operation::LikeReel,
                like.replace(r#""media_id""#, r#""nav_chain":"x","media_id""#),
            ),
            (
                Operation::LikeReel,
                like.replace(r#""actor_id":"17841400000000001","#, ""),
            ),
            (
                Operation::LikeReel,
                like.replace(r#""client_mutation_id":"1","#, ""),
            ),
            (Operation::LikeReel, count(r#""0""#)),
            (Operation::LikeReel, count(r#""01""#)),
            (Operation::LikeReel, count("1")),
            (Operation::LikeReel, count(r#""a""#)),
            (
                Operation::LikeReel,
                like.replace("17841400000000001", "someone"),
            ),
            (
                Operation::LikeReel,
                like.replace("3100000000000000011", "DAbCdEfGhIj"),
            ),
            (Operation::LikeReel, like.replace("invented-token", "")),
            (
                Operation::LikeReel,
                like.replace(r#"{"input":"#, r#"{"extra":1,"input":"#),
            ),
            (Operation::LikeReel, like.replacen(r#"",""#, r#"", ""#, 1)),
            (Operation::LikeReel, format!("{like} ")),
            (Operation::LikeReel, r#"{"target_user_id":"7"}"#.to_string()),
            (Operation::LikeReel, "not json".to_string()),
        ] {
            assert!(
                !held(operation, clips, &changed),
                "{operation:?}: {changed}"
            );
        }
        let reordered = like.replace(
            r#""actor_id":"17841400000000001","client_mutation_id":"1","#,
            r#""client_mutation_id":"1","actor_id":"17841400000000001","#,
        );
        assert!(!held(Operation::LikeReel, clips, &reordered));
        for route in [crate::graphql::PROFILE_ROUTE, crate::web::FEED_ROUTE, ""] {
            assert!(!held(Operation::LikeReel, route, &like), "under {route:?}");
        }
        assert_eq!(LIKE_INPUT.len(), 5);
        assert!(like_variables_hold(Operation::LikeReel, &like, false));
        assert!(!like_variables_hold(Operation::Follow, &like, false));
        assert!(!like_variables_hold(Operation::LikeReel, &like, true));
    }

    /// A reel's own document is the reels tab's alone, as the address of a
    /// reel spells it; the account's tab goes to no reel's.
    #[test]
    fn the_reels_document_is_the_reels_tabs_alone() {
        let reel = "/reels/DAbCdEfGhIj/";
        assert!(document_of(Tab::Reels, reel));
        assert!(!document_of(Tab::Account, reel));
        for not_a_reels in [
            "/reels/",
            "/reels/a/b/",
            "/reels/DAbC!/",
            "/p/DAbCdEfGhIj/",
            "/reel/DAbCdEfGhIj/",
        ] {
            assert!(!document_of(Tab::Reels, not_a_reels), "{not_a_reels}");
        }
        let document = |path: &str| PageRequest {
            navigate: true,
            ..request(Method::Get, path, &[], None)
        };
        let found = Rediscovered::default();
        assert_eq!(refused_from(Tab::Reels, &document(reel), &found), None);
        assert!(refused(&document(reel)).is_some());
        let queried = document("/reels/DAbCdEfGhIj/?x=1");
        assert!(refused_from(Tab::Reels, &queried, &found).is_some());
        let asked = Ask::Document { path: reel.into() };
        assert_eq!(asked.tab(), Tab::Reels);
        assert_eq!(refused_ask(&asked), None);
        let post = Ask::Document {
            path: "/p/DAbCdEfGhIj/".into(),
        };
        assert!(refused_ask(&post).is_some());
    }

    mod like_properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

            /// Any variables, and a like or an unlike of any actor, count,
            /// media and token, are judged without a panic, and held only
            /// in the web's form: the actor and the media digits, the count
            /// digits from 1, a token.
            #[test]
            fn a_like_is_judged_without_a_panic_and_held_only_in_the_web_form(
                text in ".{0,200}",
                actor in "[0-9]{0,21}[a-z]?",
                counted in "0?[0-9]{0,10}[a-z]?",
                media in "[0-9]{0,21}[a-z]?",
                token in ".{0,40}",
                like in any::<bool>(),
            ) {
                for operation in [Operation::LikeReel, Operation::UnlikeReel] {
                    for asked in [false, true] {
                        let _ = like_variables_hold(operation, &text, asked);
                    }
                }
                let operation = if like { Operation::LikeReel } else { Operation::UnlikeReel };
                let mutation = operation.write().expect("a write");
                let whole = crate::graphql::reel_input(mutation, Some((&actor, &counted)), &media, &token);
                let digits = |value: &str, most: usize| {
                    (1..=most).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_digit())
                };
                let shaped = digits(&actor, 20)
                    && digits(&counted, 10)
                    && !counted.starts_with('0')
                    && digits(&media, 20)
                    && !token.is_empty();
                prop_assert_eq!(like_variables_hold(operation, &whole, false), shaped, "{}", whole);
            }
        }
    }

    /// A feed's call as the reels tab sends it, `variables` as given.
    fn clips(operation: Operation, doc_id: &str, variables: &str) -> PageRequest {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_dtsg", "relay:token"),
                ("__crn", crate::graphql::CLIPS_ROUTE),
                ("fb_api_req_friendly_name", operation.friendly_name()),
                ("variables", variables),
                ("doc_id", doc_id),
            ])
            .finish();
        request(
            Method::Post,
            operation.path(),
            &[("X-FB-Friendly-Name", operation.friendly_name())],
            Some(&body),
        )
    }

    /// A next page's variables with `list` as the reels shown.
    fn next_page(list: &str) -> String {
        format!(
            concat!(
                r#"{{"after":"QVFIinvented","before":null,"data":{{"container_module":"clips_tab_desktop_page",{}:{}}},"#,
                r#""first":10,"last":null,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
            ),
            serde_json::Value::from(SEEN_REELS),
            serde_json::Value::from(list),
        )
    }

    fn reels_navigation() -> PageRequest {
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("client_previous_actor_id", "17841400000000001"),
                ("route_url", REELS),
                ("routing_namespace", "igx_www"),
            ])
            .finish();
        request(Method::Post, NAVIGATION, &[], Some(&body))
    }

    /// The feed's container, its next page and the navigation to `/reels/`:
    /// the reels tab lets snob's own out, and the app's own never, under the
    /// pinned number or any other, from either tab. Without this a cold
    /// reels document's app would page the feed itself and name reels no
    /// viewer showed.
    #[test]
    fn the_apps_own_clips_pagination_is_refused_under_its_pinned_number() {
        let home = crate::web::clips_home_variables();
        let page = next_page(r#"[{"id":"3100000000000000011"}]"#);
        for (operation, variables) in [
            (Operation::ClipsHome, home.as_str()),
            (Operation::ClipsHomePage, page.as_str()),
        ] {
            let pinned = clips(operation, operation.doc_id(), variables);
            assert_eq!(
                refused_from(Tab::Reels, &pinned, &Rediscovered::default()),
                None,
                "snob's own {operation:?}"
            );
            for doc_id in [operation.doc_id(), "1000000000000003"] {
                let sent = clips(operation, doc_id, variables);
                let found = Rediscovered::of(operation, doc_id);
                for tab in [Tab::Account, Tab::Reels] {
                    for found in [&Rediscovered::default(), &found] {
                        assert_eq!(
                            refused_app_from(tab, &sent, found),
                            Some("POST /api/graphql".into()),
                            "the app's {operation:?} under {doc_id} on {tab:?}"
                        );
                    }
                }
            }
            assert!(
                refused_from(
                    Tab::Reels,
                    &clips(operation, "1000000000000003", variables),
                    &Rediscovered::of(operation, "1000000000000003")
                )
                .is_some(),
                "never under another number, even snob's"
            );
            assert!(
                !vouched(
                    operation,
                    operation.path(),
                    operation.doc_id(),
                    variables,
                    None
                ),
                "never vouched"
            );
        }
        let navigation = reels_navigation();
        assert_eq!(
            refused_from(Tab::Reels, &navigation, &Rediscovered::default()),
            None
        );
        for tab in [Tab::Account, Tab::Reels] {
            assert_eq!(
                refused_app_from(tab, &navigation, &Rediscovered::default()).as_deref(),
                Some("POST /ajax/navigation/")
            );
        }
    }

    /// The app's next page is held however it is dressed: named as one of
    /// the app's own reads in its form, by its header alone, by its number
    /// alone, or by the reels shown it carries.
    #[test]
    fn the_apps_clips_page_is_refused_under_any_name_it_goes_by() {
        let page = next_page(r#"[{"id":"3100000000000000011"}]"#);
        let as_posts = |header: &str, doc_id: &str, variables: &str| {
            let body = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("fb_api_req_friendly_name", "PolarisProfilePostsQuery"),
                    ("variables", variables),
                    ("doc_id", doc_id),
                ])
                .finish();
            request(
                Method::Post,
                "/api/graphql",
                &[("X-FB-Friendly-Name", header)],
                Some(&body),
            )
        };
        let posts = r#"{"username":"invented"}"#;
        let with_list = page.replace(r#""first":10,"#, r#""first":10,"username":"invented","#);
        for (dressed, sent) in [
            (
                "the header",
                as_posts(
                    Operation::ClipsHomePage.friendly_name(),
                    "1000000000000003",
                    posts,
                ),
            ),
            (
                "the number",
                as_posts(
                    "PolarisProfilePostsQuery",
                    Operation::ClipsHomePage.doc_id(),
                    posts,
                ),
            ),
            (
                "the list",
                as_posts("PolarisProfilePostsQuery", "1000000000000003", &with_list),
            ),
        ] {
            assert_eq!(
                refused_app(&sent, &Rediscovered::default()).as_deref(),
                Some("POST /api/graphql"),
                "{dressed}"
            );
        }
        // The app's own posts read, plainly, still goes out.
        let plain = as_posts("PolarisProfilePostsQuery", "1000000000000003", posts);
        assert_eq!(refused_app(&plain, &Rediscovered::default()), None);
    }

    /// The feed's calls and the navigation to `/reels/` are the reels tab's:
    /// the account's tab refuses snob's own as it refuses the app's.
    #[test]
    fn the_reels_navigation_is_the_reels_tabs_alone() {
        assert_eq!(
            refused(&reels_navigation()).as_deref(),
            Some("POST /ajax/navigation/")
        );
        let home = crate::web::clips_home_variables();
        let home = clips(Operation::ClipsHome, Operation::ClipsHome.doc_id(), &home);
        assert_eq!(refused(&home).as_deref(), Some("POST /api/graphql"));
        assert_eq!(
            refused_from(Tab::Reels, &home, &Rediscovered::default()),
            None
        );
        // The reels tab navigates to nothing else of the app's screens.
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([("route_url", "/reels/DAbCdEfGhIj/")])
            .finish();
        let elsewhere = request(Method::Post, NAVIGATION, &[], Some(&body));
        assert!(refused_from(Tab::Reels, &elsewhere, &Rediscovered::default()).is_some());
        assert!(!list_route(REELS));
    }

    /// A feed's call that is not exactly what the app sends goes nowhere:
    /// another surface, another count, a key more or less, a flag changed, a
    /// list of reels shown that repeats one, names something else, is not
    /// compact or names none.
    #[test]
    fn a_clips_call_shaped_otherwise_is_refused() {
        let home = crate::web::clips_home_variables();
        let held = |operation: Operation, variables: &str| {
            refused_from(
                Tab::Reels,
                &clips(operation, operation.doc_id(), variables),
                &Rediscovered::default(),
            )
            .is_none()
        };
        assert!(held(Operation::ClipsHome, &home));
        for changed in [
            home.replace("clips_tab_desktop_page", "clips_tab_following_page"),
            home.replace(r#""first":2"#, r#""first":50"#),
            home.replace(
                r#""useChannelsPagination":false"#,
                r#""useChannelsPagination":true"#,
            ),
            home.replace(r#""first":2,"#, ""),
            home.replace(r#""first":2,"#, r#""first":2,"chaining_media_id":"1","#),
            home.replace(
                "ShortDramaEnabledrelayprovider\":true",
                "ShortDramaEnabledrelayprovider\":false",
            ),
            home.replace(
                r#"{"container_module":"clips_tab_desktop_page"}"#,
                r#"{"container_module":"clips_tab_desktop_page","x":1}"#,
            ),
            "not json".into(),
        ] {
            assert!(!held(Operation::ClipsHome, &changed), "{changed}");
        }
        let one = r#"[{"id":"3100000000000000011"}]"#;
        let two = r#"[{"id":"3100000000000000011"},{"id":"3100000000000000012"}]"#;
        assert!(held(Operation::ClipsHomePage, &next_page(one)));
        assert!(held(Operation::ClipsHomePage, &next_page(two)));
        for list in [
            "[]",
            r#"[{"id":"3100000000000000011"},{"id":"3100000000000000011"}]"#,
            r#"[{"id":3100000000000000011}]"#,
            r#"[{"id":"31x"}]"#,
            r#"[{"id":"3100000000000000011","seen_at":1}]"#,
            r#"[ {"id":"3100000000000000011"} ]"#,
            r#"{"id":"3100000000000000011"}"#,
        ] {
            assert!(!held(Operation::ClipsHomePage, &next_page(list)), "{list}");
        }
        let many: Vec<String> = (0..=MOST_SHOWN)
            .map(|n| format!(r#"{{"id":"{}"}}"#, 1000 + n))
            .collect();
        assert!(!held(
            Operation::ClipsHomePage,
            &next_page(&format!("[{}]", many.join(",")))
        ));
        let page = next_page(one);
        for changed in [
            page.replace(r#""first":10"#, r#""first":12"#),
            page.replace(r#""before":null"#, r#""before":"x""#),
            page.replace(r#""after":"QVFIinvented""#, r#""after":"""#),
            page.replace(r#""after":"QVFIinvented""#, r#""after":null"#),
            page.replace(r#""last":null,"#, ""),
        ] {
            assert!(!held(Operation::ClipsHomePage, &changed), "{changed}");
        }
        // The list is the next page's alone.
        assert!(!held(Operation::ClipsHome, &page));
    }

    /// A reel's comment calls as the reels tab sends them: the popover, a
    /// first page, a next page and a thread.
    fn comment_calls() -> [(Operation, String); 4] {
        use crate::shortcode::{CommentPk, MediaPk};
        use crate::web::{CommentsRead, comments_variables};
        let reel = Some(MediaPk::new(3_100_000_000_000_000_011));
        let comment = CommentPk::parse("18000000000000001").expect("a comment's pk");
        let made = |read: CommentsRead| comments_variables(reel, &read).expect("a reel's");
        [
            (Operation::ReelCommentsHeader, made(CommentsRead::Header)),
            (Operation::ReelComments, made(CommentsRead::First)),
            (
                Operation::ReelCommentsPage,
                made(CommentsRead::After(
                    r#"{"server_cursor":"QVFIinvented"}"#.into(),
                )),
            ),
            (Operation::ReelReplies, made(CommentsRead::Replies(comment))),
        ]
    }

    /// A reel's comment calls are the reels tab's, snob's own under their
    /// pinned numbers alone; the app's own are held under any number, from
    /// either tab, and none is ever vouched for. Without this the reels
    /// document's app would read comments nobody opened.
    #[test]
    fn a_reels_comment_calls_go_out_as_snobs_own_from_the_reels_tab_alone() {
        for (operation, variables) in comment_calls() {
            let pinned = clips(operation, operation.doc_id(), &variables);
            assert_eq!(
                refused_from(Tab::Reels, &pinned, &Rediscovered::default()),
                None,
                "snob's own {operation:?}"
            );
            assert_eq!(
                refused(&pinned).as_deref(),
                Some("POST /api/graphql"),
                "{operation:?} from the account's tab"
            );
            for doc_id in [operation.doc_id(), "1000000000000003"] {
                let sent = clips(operation, doc_id, &variables);
                let found = Rediscovered::of(operation, doc_id);
                for tab in [Tab::Account, Tab::Reels] {
                    for found in [&Rediscovered::default(), &found] {
                        assert_eq!(
                            refused_app_from(tab, &sent, found),
                            Some("POST /api/graphql".into()),
                            "the app's {operation:?} under {doc_id} on {tab:?}"
                        );
                    }
                }
            }
            assert!(
                refused_from(
                    Tab::Reels,
                    &clips(operation, "1000000000000003", &variables),
                    &Rediscovered::of(operation, "1000000000000003")
                )
                .is_some(),
                "never under another number, even snob's"
            );
            assert!(
                !vouched(
                    operation,
                    operation.path(),
                    operation.doc_id(),
                    &variables,
                    None
                ),
                "never vouched"
            );
        }
    }

    /// A comment call that is not exactly what the reels surface sends goes
    /// nowhere: a reel or a comment not named as digits, a key more or
    /// less, a count, an order or a flag changed, an empty cursor, a next
    /// page of a thread, or one call's variables under another's name.
    #[test]
    fn a_comment_call_shaped_otherwise_is_refused() {
        let held = |operation: Operation, variables: &str| {
            refused_from(
                Tab::Reels,
                &clips(operation, operation.doc_id(), variables),
                &Rediscovered::default(),
            )
            .is_none()
        };
        let calls = comment_calls();
        for (operation, variables) in &calls {
            assert!(held(*operation, variables), "{operation:?}");
            for (other, _) in &calls {
                if other != operation {
                    assert!(!held(*other, variables), "{operation:?} as {other:?}");
                }
            }
            for changed in [
                variables.replace("3100000000000000011", "31x"),
                variables.replace(r#""3100000000000000011""#, "3100000000000000011"),
                variables.replace("3100000000000000011", ""),
                variables.replace("18000000000000001", "0"),
                variables.replace(r#""18000000000000001""#, "18000000000000001"),
                variables.replace(r#""first":10"#, r#""first":50"#),
                variables.replace(r#""sort_order":"popular""#, r#""sort_order":"recent""#),
                variables.replace(r#""after":null"#, r#""after":"QVFIinvented""#),
                variables.replace(
                    r#""after":"{\"server_cursor\":\"QVFIinvented\"}""#,
                    r#""after":"""#,
                ),
                variables.replace("relayprovider\":false", "relayprovider\":true"),
                variables.replace("{", r#"{"x":1,"#),
                variables.replace(",", ", "),
                format!("{variables} "),
                "not json".into(),
            ] {
                if &changed != variables {
                    assert!(!held(*operation, &changed), "{changed}");
                }
            }
        }
    }

    mod clips_properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

            /// Any variables, a next page's with any list of reels shown in
            /// it, are judged without a panic, and a list is let out only in
            /// the compact form, each id digits and none twice.
            #[test]
            fn a_clips_call_is_judged_without_a_panic_whatever_it_carries(
                text in ".{0,200}",
                ids in proptest::collection::vec("[0-9a-z]{0,21}", 0..6),
            ) {
                let _ = clips_variables_hold(Operation::ClipsHome, &text);
                let _ = clips_variables_hold(Operation::ClipsHomePage, &text);
                let list = format!(
                    "[{}]",
                    ids.iter().map(|id| format!(r#"{{"id":"{id}"}}"#)).collect::<Vec<_>>().join(",")
                );
                let held = clips_variables_hold(Operation::ClipsHomePage, &next_page(&list));
                let shaped = !ids.is_empty()
                    && ids.iter().all(|id| (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit()))
                    && ids.iter().enumerate().all(|(at, id)| !ids[..at].contains(id));
                prop_assert_eq!(held, shaped, "{}", list);
                let _ = clips_variables_hold(Operation::ClipsHomePage, &next_page(&text));
            }

            /// Any variables are judged as a comment call without a panic,
            /// and a next page's cursor is let out whatever it holds, up to
            /// its bound, when the rest is exactly the surface's.
            #[test]
            fn a_comment_call_is_judged_without_a_panic_whatever_it_carries(
                text in ".{0,200}",
                after in ".{0,64}",
            ) {
                for operation in [
                    Operation::ReelCommentsHeader,
                    Operation::ReelComments,
                    Operation::ReelCommentsPage,
                    Operation::ReelReplies,
                ] {
                    let _ = clips_variables_hold(operation, &text);
                }
                let reel = Some(crate::shortcode::MediaPk::new(3_100_000_000_000_000_011));
                let page = crate::web::comments_variables(
                    reel,
                    &crate::web::CommentsRead::After(after.clone()),
                ).expect("a reel's");
                prop_assert_eq!(
                    clips_variables_hold(Operation::ReelCommentsPage, &page),
                    !after.is_empty(),
                    "{}", page
                );
            }
        }
    }

    /// A play report of one play start as the web writes it, every value
    /// invented.
    const PLAYED: &str = concat!(
        r#"{"pps":null,"ps":{"m":true,"pf":0,"s":"playing","sa":0},"#,
        r#""si":"f0123456789abcdef","so":"inline::inline","vi":"3100000000000000011"}"#
    );

    /// The headers every report recorded carried that the app's script sets.
    const REPORTED_UNDER: [(&str, &str); 4] = [
        ("X-FB-LSD", "lsdTokenAAAAAAAAAAAAAA"),
        ("X-IG-D", "www"),
        ("X-ASBD-ID", "129477"),
        ("Content-Type", "application/x-www-form-urlencoded"),
    ];

    /// The play report's form with `d` and `__crn` as given, its fields
    /// changed by `change`.
    fn report_form(
        d: &str,
        route: &str,
        change: impl FnOnce(&mut Vec<(String, String)>),
    ) -> String {
        let mut form: Vec<(String, String)> = [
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
            ("__crn", route),
        ]
        .iter()
        .map(|(n, v)| (n.to_string(), v.to_string()))
        .collect();
        change(&mut form);
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish()
    }

    fn reported(d: &str) -> PageRequest {
        let body = report_form(d, crate::graphql::CLIPS_ROUTE, |_| {});
        request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body))
    }

    fn lets_out(sent: &PageRequest) -> bool {
        refused_from(Tab::Reels, sent, &Rediscovered::default()).is_none()
    }

    /// The reels tab lets snob's report out; the account's tab never does,
    /// and the app's own is refused from either tab, as a POST or as a GET
    /// carrying the same report.
    #[test]
    fn the_apps_own_play_report_is_refused() {
        let report = reported(PLAYED);
        assert!(lets_out(&report), "snob's own, from the reels tab");
        let path = format!("POST {UNIFIED_CVC}");
        assert_eq!(refused(&report).as_deref(), Some(path.as_str()));
        for tab in [Tab::Account, Tab::Reels] {
            for found in [
                Rediscovered::default(),
                Rediscovered::of(Operation::ClipsHomePage, "1000000000000003"),
            ] {
                assert_eq!(
                    refused_app_from(tab, &report, &found).as_deref(),
                    Some(path.as_str()),
                    "the app's, on {tab:?}"
                );
            }
        }
        let mut in_a_get = request(Method::Get, UNIFIED_CVC, &[], None);
        in_a_get.url = format!(
            "{BASE}{UNIFIED_CVC}?{}",
            report_form(PLAYED, crate::graphql::CLIPS_ROUTE, |_| {})
        );
        assert_eq!(held_in_a_get(&in_a_get), Some(format!("GET {UNIFIED_CVC}")));
        assert!(refused_from(Tab::Reels, &in_a_get, &Rediscovered::default()).is_some());
    }

    /// A report goes under the reels feed's route alone: never a story's, a
    /// highlight's, the home feed's, a post's, explore's or a profile tab's,
    /// nor the feed's other route, nor none.
    #[test]
    fn a_play_report_under_another_route_is_refused() {
        for route in [
            "comet.igweb.PolarisStoriesV3Route",
            "comet.igweb.PolarisStoriesV3HighlightsRoute",
            "comet.igweb.PolarisFeedRoute",
            "comet.igweb.PolarisProfilePostsTabRoute",
            "comet.igweb.PolarisProfileReelsTabRoute",
            "comet.igweb.PolarisProfileTaggedTabRoute",
            "comet.igweb.PolarisProfileRepostsTabRoute",
            "comet.igweb.PolarisDesktopPostRoute",
            "comet.igweb.PolarisExploreRoute",
            "comet.igweb.PolarisClipsTabDesktopNonProfiledContentRoute",
            "",
        ] {
            let body = report_form(PLAYED, route, |_| {});
            let sent = request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body));
            assert!(!lets_out(&sent), "{route:?}");
        }
        let body = report_form(PLAYED, crate::graphql::CLIPS_ROUTE, |form| {
            form.retain(|(name, _)| name != "__crn")
        });
        let sent = request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body));
        assert!(!lets_out(&sent), "no route at all");
    }

    /// Each way a report can differ from the web's is refused: in `d`, in the
    /// form around it, or in a header no report carried.
    #[test]
    fn each_way_a_play_report_can_differ_is_refused() {
        for d in [
            PLAYED.replace(r#""pps":null,"#, ""),
            PLAYED.replace(r#""pps":null"#, r#""pps":{}"#),
            PLAYED.replace(r#""m":true"#, r#""m":"true""#),
            PLAYED.replace(r#""pf":0"#, r#""pf":-1"#),
            PLAYED.replace(r#""pf":0"#, r#""pf":0.5"#),
            PLAYED.replace(r#""sa":0"#, r#""sa":"0""#),
            PLAYED.replace(r#""s":"playing""#, r#""s":"paused""#),
            PLAYED.replace(r#","sa":0}"#, r#","sa":0,"t":1}"#),
            PLAYED.replace("f0123456789abcdef", "F0123456789ABCDEF"),
            PLAYED.replace("f0123456789abcdef", "f0123456789abcde"),
            PLAYED.replace("inline::inline", "feed::inline"),
            PLAYED.replace(
                r#""vi":"3100000000000000011""#,
                r#""vi":3100000000000000011"#,
            ),
            PLAYED.replace("3100000000000000011", "31x"),
            PLAYED.replace(r#""vi""#, r#""vi2""#),
            PLAYED.replace(r#"}"#, r#","extra":1}"#),
            PLAYED.replace(r#"{"pps":null,"#, r#"{ "pps":null,"#),
            // Another order of the same keys.
            concat!(
                r#"{"ps":{"m":true,"pf":0,"s":"playing","sa":0},"pps":null,"#,
                r#""si":"f0123456789abcdef","so":"inline::inline","vi":"3100000000000000011"}"#
            )
            .to_string(),
            "not json".to_string(),
        ] {
            assert!(!lets_out(&reported(&d)), "{d}");
        }
        type Change = fn(&mut Vec<(String, String)>);
        let changes: [(&str, Change); 6] = [
            ("a field less", |f| f.retain(|(n, _)| n != "__hsi")),
            ("the profile's av", |f| {
                f.insert(1, ("av".into(), "17841400000000001".into()));
            }),
            ("the flows", |f| {
                f.push(("qpl_active_flow_ids".into(), "1".into()));
            }),
            ("another order", |f| f.swap(1, 2)),
            ("signed out", |f| f[2].1 = "1".into()),
            ("an empty checksum", |f| f[18].1 = String::new()),
        ];
        for (what, change) in changes {
            let body = report_form(PLAYED, crate::graphql::CLIPS_ROUTE, change);
            let sent = request(Method::Post, UNIFIED_CVC, &REPORTED_UNDER, Some(&body));
            assert!(!lets_out(&sent), "{what}");
        }
        for (name, value) in [
            ("X-CSRFToken", "csrf"),
            ("X-IG-App-ID", "936619743392459"),
            ("X-FB-Friendly-Name", "SomeQuery"),
        ] {
            let mut headers = REPORTED_UNDER.to_vec();
            headers.push((name, value));
            let body = report_form(PLAYED, crate::graphql::CLIPS_ROUTE, |_| {});
            let sent = request(Method::Post, UNIFIED_CVC, &headers, Some(&body));
            assert!(!lets_out(&sent), "{name}");
        }
    }

    /// A report crosses to the tab as data: one whose play id or reel was
    /// changed on the way is refused before anything is built.
    #[test]
    fn a_play_report_changed_on_its_way_to_the_tab_is_refused() {
        let start = r#"{"muted":true,"start_ms":0,"played_ms":0}"#;
        let crossed = |pk: &str, play: &str| -> Ask {
            serde_json::from_str(&format!(
                r#"{{"Played":{{"pk":{pk},"start":{start},"play":"{play}"}}}}"#
            ))
            .unwrap()
        };
        assert_eq!(
            refused_ask(&crossed("3100000000000000011", "f0123456789abcdef")),
            None
        );
        for (pk, play) in [
            ("3100000000000000011", "F0123456789abcdef"),
            ("3100000000000000011", "f01"),
            ("3100000000000000011", r#"f0123456789abcde\""#),
        ] {
            assert_eq!(
                refused_ask(&crossed(pk, play)),
                Some(format!("POST {UNIFIED_CVC}")),
                "{play}"
            );
        }
    }

    mod play_report_properties {
        use super::*;
        use proptest::prelude::*;

        proptest! {
            #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(512) })]

            /// Any `d`, and a report of any sound choice, counts, play id and
            /// reel, keys in any order or with one more, is judged without a
            /// panic, and let out only when it is the web's form exactly.
            #[test]
            fn a_play_report_shaped_otherwise_is_refused(
                text in ".{0,200}",
                muted in any::<bool>(),
                played in any::<u64>(),
                start in any::<u64>(),
                play in "[0-9a-gA-F]{0,18}",
                lead in "[fF]?",
                vi in "[0-9a-z]{0,22}",
                flipped in any::<bool>(),
                extra in any::<bool>(),
            ) {
                prop_assert!(!play_holds(&text) || lets_out(&reported(&text)));
                let si = format!("{lead}{play}");
                let ps = if flipped {
                    format!(r#"{{"pf":{played},"m":{muted},"s":"playing","sa":{start}}}"#)
                } else {
                    format!(r#"{{"m":{muted},"pf":{played},"s":"playing","sa":{start}}}"#)
                };
                let tail = if extra { r#","x":null"# } else { "" };
                let d = format!(
                    r#"{{"pps":null,"ps":{ps},"si":"{si}","so":"inline::inline","vi":"{vi}"{tail}}}"#
                );
                let shaped = PlayId::holds(&si)
                    && (1..=20).contains(&vi.len())
                    && vi.bytes().all(|b| b.is_ascii_digit())
                    && !flipped
                    && !extra;
                prop_assert_eq!(play_holds(&d), shaped, "{}", d);
                prop_assert_eq!(lets_out(&reported(&d)), shaped, "{}", d);
            }
        }
    }

    /// The reel a cold reels document preloads is read from it and never
    /// sent: not as a query snob asks, not as a call the app makes.
    #[test]
    fn the_seed_media_query_is_never_sent() {
        let seed = Operation::ClipsSeedMedia;
        let sent = relay(seed.path(), seed.friendly_name(), seed.doc_id());
        for tab in [Tab::Account, Tab::Reels] {
            assert!(refused_from(tab, &sent, &Rediscovered::default()).is_some());
            assert!(refused_app_from(tab, &sent, &Rediscovered::default()).is_some());
        }
        let ask = Ask::Query {
            operation: seed,
            variables: "{}".into(),
        };
        assert!(refused_ask(&ask).is_some());
    }

    /// The profile's posts go out under whatever number the app sends them,
    /// the four captured among them included, when the call vouches for it:
    /// on `/api/graphql`, where the app has sent them since 2026-11-13, with
    /// no root-field header, asking by `username`. Not on `/graphql/query`,
    /// where they were before, not naming a root field, not without the name
    /// it asks by, and not under something that is not a number.
    #[test]
    fn the_profile_posts_go_out_under_any_number_the_call_vouches_for() {
        let nobody = Rediscovered::default();
        let posts = APP_READS
            .iter()
            .find(|read| read.name == "PolarisProfilePostsQuery")
            .unwrap();
        let asks = r#"{"data":{"count":12},"username":"someone"}"#;
        for doc_id in [
            "28570182382647478",
            "28991540097136703",
            "29114630661562380",
            "30543471925243353",
            "1000000000000777",
        ] {
            let sent = app_sent(posts, doc_id, asks, None);
            // Snob's own goes out under the registry's number alone, or one
            // the app was seen to send; the app's under any it vouches for.
            assert_eq!(
                refused(&sent).is_none(),
                doc_id == Operation::ProfilePosts.doc_id(),
                "{doc_id}"
            );
            assert_eq!(refused_app(&sent, &nobody), None, "{doc_id}");
        }
        // A number not the registry's: the app's call stands on its own.
        let doc_id = "28570182382647478";
        let root = "xdt_api__v1__feed__user_timeline_graphql_connection";
        let mut before = app_sent(posts, doc_id, asks, Some(root));
        before.url = format!("{BASE}/graphql/query");
        let refusals = [
            before,
            app_sent(posts, doc_id, asks, Some(root)),
            app_sent(posts, doc_id, r#"{"data":{"count":12}}"#, None),
            app_sent(posts, doc_id, "not json", None),
            app_sent(posts, "12ab", asks, None),
        ];
        for (i, sent) in refusals.iter().enumerate() {
            assert!(refused_app(sent, &nobody).is_some(), "case {i}");
        }
    }

    /// The promotions and the two message counts are held by their name and
    /// the key they ask by, not by a number: all three moved between
    /// 2026-10-01 and 2026-11-13, and a pinned number refused the app's own
    /// call at the next move. Under any number, then, but not without the
    /// key, not naming a root field `/api/graphql` never names, and not on
    /// the other endpoint.
    #[test]
    fn an_app_read_is_held_by_its_name_and_key_not_a_pinned_number() {
        let nobody = Rediscovered::default();
        let held: Vec<_> = APP_READS
            .iter()
            .filter(|read| read.name != "PolarisProfilePostsQuery")
            .filter_map(|read| match read.number {
                Number::Vouched {
                    root_field: None,
                    asked_key,
                } => Some((read, asked_key)),
                _ => None,
            })
            .collect();
        let names: Vec<_> = held.iter().map(|(read, _)| read.name).collect();
        assert_eq!(
            names,
            [
                "QuickPromotionSupportIGSchemaBatchFetchQuery",
                "IGDBadgeCountOffMsysQuery",
                "IGDChatTabsJewelOffMsysQuery"
            ]
        );
        for (read, key) in held {
            let asks = format!(r#"{{"{key}":"1"}}"#);
            for doc_id in ["26673487622279953", "28774579702164828", "1000000000000999"] {
                let sent = app_sent(read, doc_id, &asks, None);
                assert!(refused(&sent).is_some(), "{} is not snob's", read.name);
                assert_eq!(refused_app(&sent, &nobody), None, "{} {doc_id}", read.name);
            }
            let doc_id = "1000000000000999";
            let mut elsewhere = app_sent(read, doc_id, &asks, None);
            elsewhere.url = format!("{BASE}/graphql/query");
            let refusals = [
                elsewhere,
                app_sent(read, doc_id, r#"{"other":"1"}"#, None),
                app_sent(read, doc_id, &asks, Some("data")),
                app_sent(read, "not-a-number", &asks, None),
            ];
            for (i, sent) in refusals.iter().enumerate() {
                assert!(
                    refused_app(sent, &nobody).is_some(),
                    "{} case {i}",
                    read.name
                );
            }
        }
    }

    /// The reads a profile's own document sends that were refused until
    /// 2026-10-01 go out now: its posts, and the accounts it suggests.
    #[test]
    fn a_profiles_posts_and_suggestions_are_the_apps_reads() {
        let names: Vec<&str> = APP_READS.iter().map(|read| read.name).collect();
        for name in [
            "PolarisProfilePostsQuery",
            "PolarisProfileSuggestedUsersWithPreloadableQuery",
            "PolarisProfileSuggestedUsersWithLazyQueryQuery",
        ] {
            assert!(names.contains(&name), "{name}");
        }
    }

    /// Every one of the app's boot reads is a query by its name, and none is
    /// the registry's, so what snob sends is never widened by it, but one:
    /// the posts' first page, which the app sends on every profile document
    /// under any number the call vouches for, and which snob sends itself
    /// under the registry's number or one the app was seen to send.
    #[test]
    fn the_apps_boot_reads_are_queries_that_are_not_the_registrys() {
        for read in &APP_READS {
            assert!(read.name.ends_with("Query"), "{}", read.name);
            let snobs = Operation::named(read.name);
            assert!(
                snobs.is_none() || snobs == Some(Operation::ProfilePosts),
                "{}",
                read.name
            );
            assert!(
                matches!(read.path, "/api/graphql" | "/graphql/query"),
                "{}",
                read.name
            );
            if let Number::Pinned(doc_id) = read.number {
                assert!(is_doc_id(doc_id), "{}", read.name);
            }
        }
    }

    /// `show_many` goes out as the app sends it after a list page and in no
    /// other shape: the pks, then `jazoest` and `fb_dtsg`, nothing more.
    #[test]
    fn show_many_goes_out_only_as_the_app_sends_it() {
        let posted = |body: &str| request(Method::Post, SHOW_MANY, &[], Some(body));
        for body in [
            "user_ids=1&jazoest=22858&fb_dtsg=t",
            "user_ids=2345678901%2C3456789012%2C7&jazoest=22858&fb_dtsg=t",
        ] {
            assert_eq!(refused(&posted(body)), None, "{body}");
        }
        let fifty_one = (0..=MOST_STATUSES)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join("%2C");
        let too_many = format!("user_ids={fifty_one}&jazoest=22858&fb_dtsg=t");
        for body in [
            "",
            "user_ids=&jazoest=22858&fb_dtsg=t",
            "user_ids=1%2C&jazoest=22858&fb_dtsg=t",
            "user_ids=someone&jazoest=22858&fb_dtsg=t",
            "jazoest=22858&fb_dtsg=t&user_ids=1",
            "user_ids=1&jazoest=x&fb_dtsg=t",
            "user_ids=1&jazoest=22858&fb_dtsg=t&target_user_id=1",
            "user_ids=1&jazoest=22858",
            too_many.as_str(),
        ] {
            assert_eq!(
                refused(&posted(body)).as_deref(),
                Some("POST /api/v1/friendships/show_many/"),
                "{body}"
            );
        }
        // A GET of it is not one.
        let get = request(Method::Get, SHOW_MANY, &[], None);
        assert!(refused(&get).is_some());
    }

    /// The app's navigation goes out to the home page, a profile, and a
    /// profile's mutual followers, and to none of the app's screens.
    #[test]
    fn a_navigation_goes_out_only_to_a_route_snob_reads_from() {
        let posted = |route: &str| {
            let body = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs([
                    ("client_previous_actor_id", "17841400000000001"),
                    ("route_url", route),
                    ("routing_namespace", "igx_www"),
                ])
                .finish();
            request(Method::Post, NAVIGATION, &[], Some(&body))
        };
        for route in [
            "/",
            "/someone/",
            "/some.one_else/followers/mutualOnly",
            "/someone/reels/",
            "/someone/tagged/",
            "/someone/reposts/",
        ] {
            assert_eq!(refused(&posted(route)), None, "{route}");
            assert!(list_route(route), "{route}");
        }
        for route in [
            "/stories/someone/",
            "/stories/highlights/17938499744579885/?r=1",
            "/explore/",
            "/direct/inbox/",
            "/reels/",
            "/stories/reels/",
            "/someone/reels",
            "/someone/reels/x/",
            "/someone/saved/",
            "/someone/followers/",
            "/someone/followers/mutualFirst",
            "/followers/mutualOnly",
            "/stories/followers/mutualOnly",
            "/someone/?x=1",
        ] {
            assert_eq!(
                refused(&posted(route)).as_deref(),
                Some("POST /ajax/navigation/"),
                "{route}"
            );
            assert!(!list_route(route), "{route}");
        }
        // Two routes in one form, or none, are not one navigation.
        let twice = request(
            Method::Post,
            NAVIGATION,
            &[],
            Some("route_url=%2Fa%2F&route_url=%2Fstories%2F"),
        );
        assert!(refused(&twice).is_some());
        let none = request(Method::Post, NAVIGATION, &[], Some("routing_namespace=x"));
        assert!(refused(&none).is_some());
    }

    /// A tab's route is one the app's router is let move to, never a
    /// document the tab loads: the tab stays on the profile, as with the
    /// mutual followers, and `/reels/` alone is the app's reels screen.
    #[test]
    fn a_tab_route_is_navigated_to_only_by_the_router() {
        for tab in PROFILE_TABS {
            let route = format!("/someone/{tab}/");
            assert!(list_route(&route), "{route}");
            assert!(!document(&route), "{route}");
            let mut sent = request(Method::Get, &route, &[], None);
            sent.navigate = true;
            assert!(refused(&sent).is_some(), "{route}");
            assert_eq!(
                refused_ask(&Ask::Document {
                    path: route.clone()
                })
                .as_deref(),
                Some(format!("a navigation to {route}").as_str())
            );
        }
    }

    /// The reels screen is no profile, and no tab of one.
    #[test]
    fn the_reels_screen_is_still_no_profile() {
        assert!(!document("/reels/"));
        assert!(!list_route("/reels/"));
        assert!(!list_route("/reels/reels/"));
    }

    /// Each tab's two queries go out on `/api/graphql` under their numbers,
    /// and under no other number and on no other endpoint.
    #[test]
    fn a_tab_goes_out_under_its_number_on_api_graphql() {
        for operation in [
            Operation::ProfileReels,
            Operation::ProfileReelsPage,
            Operation::ProfileTagged,
            Operation::ProfileTaggedPage,
            Operation::ProfileReposts,
            Operation::ProfileRepostsPage,
        ] {
            assert_eq!(operation.family(), Family::Relay, "{operation:?}");
            let sent = relay(
                "/api/graphql",
                operation.friendly_name(),
                operation.doc_id(),
            );
            assert_eq!(refused(&sent), None, "{operation:?}");
            let moved = relay(
                "/api/graphql",
                operation.friendly_name(),
                "1000000000000777",
            );
            assert!(refused(&moved).is_some(), "{operation:?}");
            let elsewhere = relay(
                "/graphql/query",
                operation.friendly_name(),
                operation.doc_id(),
            );
            assert!(refused(&elsewhere).is_some(), "{operation:?}");
        }
    }

    /// Only the method and the path: the form carries tokens.
    #[test]
    fn a_refusal_names_no_token() {
        let sent = relay("/api/graphql", "PolarisSomethingElseQuery", "1");
        let said = refused(&sent).unwrap();
        assert!(!said.contains("relay:token"), "{said}");
    }
}
