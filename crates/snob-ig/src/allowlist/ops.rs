use std::collections::HashMap;

use snob_core::Pk;

use crate::graphql::Mutation;
use crate::shortcode::{CommentPk, MediaPk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Relay,
    RelayQuery,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Operation {
    ProfilePage,
    HoverCard,
    HighlightsTray,
    HighlightsPage,
    ReelGallery,
    ReelGalleryPage,
    ReelStandalone,
    StoriesTray,
    NoteBubble,
    SchoolPartnerBadge,
    ProfilePosts,
    ProfilePostsPage,
    ProfileReels,
    ProfileReelsPage,
    ProfileTagged,
    ProfileTaggedPage,
    ProfileReposts,
    ProfileRepostsPage,
    PostLikers,
    ClipsHome,
    ClipsHomePage,
    ClipsSeedMedia,
    ReelCommentsHeader,
    ReelComments,
    ReelCommentsPage,
    ReelReplies,
    Follow,
    Unfollow,
    LikeReel,
    UnlikeReel,
    LikePost,
    UnlikePost,
    SavePost,
    UnsavePost,
    Repost,
    UndoRepost,
    HomeFeedPage,
    LikeStory,
    UnlikeStory,
    StorySeen,
}

impl Operation {
    pub const ALL: [Self; 40] = [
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
        Self::HomeFeedPage,
        Self::LikePost,
        Self::UnlikePost,
        Self::SavePost,
        Self::UnsavePost,
        Self::Repost,
        Self::UndoRepost,
        Self::LikeStory,
        Self::UnlikeStory,
        Self::StorySeen,
    ];

    pub fn named(name: &str) -> Option<Self> {
        Self::all_named(name).next()
    }

    pub fn all_named(name: &str) -> impl Iterator<Item = Self> + '_ {
        Self::ALL
            .into_iter()
            .filter(move |operation| operation.friendly_name() == name)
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
            Self::LikePost => Mutation::LikePost.friendly_name(),
            Self::UnlikePost => Mutation::UnlikePost.friendly_name(),
            Self::SavePost => Mutation::SavePost.friendly_name(),
            Self::UnsavePost => Mutation::UnsavePost.friendly_name(),
            Self::Repost => Mutation::Repost.friendly_name(),
            Self::UndoRepost => Mutation::UndoRepost.friendly_name(),
            Self::LikeStory => Mutation::LikeStory.friendly_name(),
            Self::UnlikeStory => Mutation::UnlikeStory.friendly_name(),
            Self::StorySeen => crate::web::SEEN_NAME,
            Self::HomeFeedPage => "PolarisFeedRootPaginationCachedQuery_subscribe",
        }
    }

    pub fn doc_id(self) -> &'static str {
        match self {
            Self::ProfilePage => "40158838120366999",
            Self::HoverCard => "28949219061332276",
            Self::HighlightsTray => "26970053832668570",
            Self::HighlightsPage => "29095961123359686",
            Self::ReelGallery => "29558612610465144",
            Self::ReelGalleryPage => "29356035377394398",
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
            Self::LikePost => Mutation::LikePost.seed_doc_id(),
            Self::UnlikePost => Mutation::UnlikePost.seed_doc_id(),
            Self::SavePost => Mutation::SavePost.seed_doc_id(),
            Self::UnsavePost => Mutation::UnsavePost.seed_doc_id(),
            Self::Repost => Mutation::Repost.seed_doc_id(),
            Self::UndoRepost => Mutation::UndoRepost.seed_doc_id(),
            Self::LikeStory => Mutation::LikeStory.seed_doc_id(),
            Self::UnlikeStory => Mutation::UnlikeStory.seed_doc_id(),
            Self::StorySeen => crate::web::SEEN_DOC_ID,
            Self::HomeFeedPage => "41260003833613225",
        }
    }

    pub fn family(self) -> Family {
        #[cfg(test)]
        if ON_QUERY.get() == Some(self) {
            return Family::RelayQuery;
        }
        match self {
            Self::HomeFeedPage => Family::RelayQuery,
            _ => Family::Relay,
        }
    }

    pub fn path(self) -> &'static str {
        match self.family() {
            Family::RelayQuery => "/graphql/query",
            _ => "/api/graphql",
        }
    }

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
            Self::ReelCommentsHeader => "fetch__XDTMediaDict",
            Self::ReelComments | Self::ReelCommentsPage => "comments_media",
            Self::ReelReplies => "fetch__XIGComment",
            Self::Follow => "xdt_create_friendship",
            Self::Unfollow => "xdt_destroy_friendship",
            Self::LikeReel | Self::LikePost => "xig_media_like",
            Self::UnlikeReel | Self::UnlikePost => "xig_media_unlike",
            Self::SavePost => "xig_media_save",
            Self::UnsavePost => "xig_media_unsave",
            Self::Repost => "xdt_create_media_note_v2",
            Self::UndoRepost => "xig_delete_repost",
            Self::LikeStory => "xig_send_story_like",
            Self::UnlikeStory => "xig_unsend_story_like",
            Self::StorySeen => "xdt_mark_story_reel_seen",
            Self::HomeFeedPage => "xdt_api__v1__feed__timeline__connection",
        }
    }

    pub fn write(self) -> Option<Mutation> {
        match self {
            Self::Follow => Some(Mutation::Follow),
            Self::Unfollow => Some(Mutation::Unfollow),
            Self::LikeReel => Some(Mutation::LikeReel),
            Self::UnlikeReel => Some(Mutation::UnlikeReel),
            Self::LikePost => Some(Mutation::LikePost),
            Self::UnlikePost => Some(Mutation::UnlikePost),
            Self::SavePost => Some(Mutation::SavePost),
            Self::UnsavePost => Some(Mutation::UnsavePost),
            Self::Repost => Some(Mutation::Repost),
            Self::UndoRepost => Some(Mutation::UndoRepost),
            Self::LikeStory => Some(Mutation::LikeStory),
            Self::UnlikeStory => Some(Mutation::UnlikeStory),
            _ => None,
        }
    }

    pub fn armed_only(self) -> bool {
        matches!(
            self,
            Self::ClipsHome
                | Self::ClipsHomePage
                | Self::ReelCommentsHeader
                | Self::ReelComments
                | Self::ReelCommentsPage
                | Self::ReelReplies
                | Self::StorySeen
        )
    }

    pub fn of_reel_comments(self) -> bool {
        matches!(
            self,
            Self::ReelCommentsHeader
                | Self::ReelComments
                | Self::ReelCommentsPage
                | Self::ReelReplies
        )
    }

    pub fn of_home(self) -> bool {
        matches!(
            self,
            Self::HomeFeedPage | Self::ReelGallery | Self::ReelGalleryPage | Self::StorySeen
        )
    }

    pub fn preloaded_only(self) -> bool {
        matches!(self, Self::ClipsSeedMedia)
    }

    pub fn never_the_apps(self) -> bool {
        self.armed_only() || matches!(self, Self::HomeFeedPage)
    }

    pub fn of_write(mutation: Mutation) -> Self {
        match mutation {
            Mutation::Follow => Self::Follow,
            Mutation::Unfollow => Self::Unfollow,
            Mutation::LikeReel => Self::LikeReel,
            Mutation::UnlikeReel => Self::UnlikeReel,
            Mutation::LikePost => Self::LikePost,
            Mutation::UnlikePost => Self::UnlikePost,
            Mutation::SavePost => Self::SavePost,
            Mutation::UnsavePost => Self::UnsavePost,
            Mutation::Repost => Self::Repost,
            Mutation::UndoRepost => Self::UndoRepost,
            Mutation::LikeStory => Self::LikeStory,
            Mutation::UnlikeStory => Self::UnlikeStory,
        }
    }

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
            Self::LikePost | Self::UnlikePost => &["include_hidden_likes_string_variant", "input"],
            Self::SavePost
            | Self::UnsavePost
            | Self::Repost
            | Self::UndoRepost
            | Self::LikeStory
            | Self::UnlikeStory => &["input"],
            Self::StorySeen => &crate::web::SEEN_KEYS,
            Self::HomeFeedPage => &["after", "before", "data", "first", "last", "variant"],
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static ON_QUERY: std::cell::Cell<Option<Operation>> =
        const { std::cell::Cell::new(None) };
}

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
        && !operation.never_the_apps()
        && !operation.preloaded_only()
        && path == operation.path()
        && is_doc_id(doc_id)
        && named
        && root_ok
}

pub(super) fn is_doc_id(doc_id: &str) -> bool {
    (10..=20).contains(&doc_id.len()) && doc_id.bytes().all(|b| b.is_ascii_digit())
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rediscovered(HashMap<Operation, String>);

impl Rediscovered {
    pub fn of(operation: Operation, doc_id: &str) -> Self {
        let mut found = Self::default();
        found.insert(operation, doc_id);
        found
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Rest {
    Followers(Pk),
    Following(Pk),
    MutualFollowers(Pk),
    MediaInfo(MediaPk),
    Comments(MediaPk),
    Likers(MediaPk),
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

    pub(super) fn keys(self) -> &'static [(&'static str, Option<&'static str>)] {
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
            Self::Replies(..) => &[
                ("min_id", Some("")),
                ("is_chronological", Some("true")),
                ("paging_direction", Some("view_more")),
            ],
        }
    }

    pub(super) fn takes_every_key(self) -> bool {
        matches!(self, Self::Replies(..))
    }
}

pub const REELS: &str = "/reels/";

pub const CLIPS_MODULE: &str = "clips_tab_desktop_page";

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

pub const MOST_SHOWN: usize = 100;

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

pub const COMMENTS_HEADER_FLAGS: [(&str, bool); 1] = [(
    "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
    false,
)];

pub const MOST_STATUSES: usize = 50;

pub const PROFILE_TABS: [&str; 3] = ["reels", "tagged", "reposts"];

pub(super) const SCREENS: [&str; 5] = ["stories", "explore", "direct", "reels", "accounts"];

pub(super) struct AppRead {
    pub(super) name: &'static str,
    pub(super) path: &'static str,
    pub(super) number: Number,
}

pub(super) enum Number {
    Pinned(&'static str),
    Vouched {
        root_field: Option<&'static str>,
        asked_key: &'static str,
    },
}

pub(super) const APP_READS: [AppRead; 8] = [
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
    AppRead {
        name: "PolarisProfilePicEditRemindersQuery",
        path: "/api/graphql",
        number: Number::Pinned("29198279623171971"),
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_registry_written_out() {
        let listed: Vec<_> = Operation::ALL
            .map(|op| (op.friendly_name(), op.doc_id(), op.path(), op.root_field()))
            .into();
        let (listed, rest) = listed.split_at(28);
        let (likes, listed_after) = rest.split_at(2);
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
                    "29558612610465144",
                    "/api/graphql",
                    "xdt_api__v1__feed__reels_media__connection"
                ),
                (
                    "PolarisStoriesV3ReelPageGalleryPaginationQuery",
                    "29356035377394398",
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
        let (feed, posts) = listed_after.split_at(1);
        assert_eq!(
            feed,
            [(
                "PolarisFeedRootPaginationCachedQuery_subscribe",
                "41260003833613225",
                "/graphql/query",
                "xdt_api__v1__feed__timeline__connection"
            )]
        );
        let save = |verb: &str, number: [&str; 2], root: &str| {
            (
                format!("usePolarisSaveMedia{verb}Mutation"),
                number.concat(),
                "/api/graphql".to_string(),
                format!("xig_media_{root}"),
            )
        };
        assert_eq!(
            posts
                .iter()
                .map(|(name, number, path, root)| (
                    name.to_string(),
                    number.to_string(),
                    path.to_string(),
                    root.to_string()
                ))
                .collect::<Vec<_>>(),
            [
                like("Like", ["29239450", "962377927"], "like"),
                like("Unlike", ["29985658", "267787028"], "unlike"),
                save("Save", ["27365486", "596441074"], "save"),
                save("Unsave", ["27371251", "859134880"], "unsave"),
                (
                    "usePolarisCreateMediaRepostMutation".to_string(),
                    "27933176649688558".to_string(),
                    "/api/graphql".to_string(),
                    "xdt_create_media_note_v2".to_string()
                ),
                (
                    "usePolarisDeleteMediaRepostByMediaIDMutation".to_string(),
                    "40277763751837685".to_string(),
                    "/api/graphql".to_string(),
                    "xig_delete_repost".to_string()
                ),
                (
                    "usePolarisStoriesV4LikeMutationLikeMutation".to_string(),
                    ["26938887", "309082050"].concat(),
                    "/api/graphql".to_string(),
                    "xig_send_story_like".to_string()
                ),
                (
                    "usePolarisStoriesV4LikeMutationUnlikeMutation".to_string(),
                    ["26510485", "515280697"].concat(),
                    "/api/graphql".to_string(),
                    "xig_unsend_story_like".to_string()
                ),
                (
                    ["PolarisStoriesV3", "Seen", "Mutation"].concat(),
                    ["26234228", "992942885"].concat(),
                    "/api/graphql".to_string(),
                    ["xdt_mark_story_reel", "_seen"].concat()
                ),
            ]
        );
        for operation in Operation::ALL {
            let name = operation.friendly_name();
            assert_eq!(
                operation.write().is_some() || operation == Operation::StorySeen,
                !["Query", "Query_connection", "Query_subscribe"]
                    .iter()
                    .any(|end| name.ends_with(end)),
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
                Operation::StorySeen,
            ]
        );
        let preloaded: Vec<_> = Operation::ALL
            .into_iter()
            .filter(|op| op.preloaded_only())
            .collect();
        assert_eq!(preloaded, [Operation::ClipsSeedMedia]);
        let snobs: Vec<_> = Operation::ALL
            .into_iter()
            .filter(|op| op.never_the_apps() && !op.armed_only())
            .collect();
        assert_eq!(snobs, [Operation::HomeFeedPage]);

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

    #[test]
    fn an_operation_is_found_by_its_friendly_name() {
        for operation in Operation::ALL {
            assert!(
                Operation::all_named(operation.friendly_name()).any(|named| named == operation),
                "{operation:?}"
            );
            assert!(Operation::named(operation.friendly_name()).is_some());
        }
        for operation in Operation::ALL {
            let named: Vec<_> = Operation::all_named(operation.friendly_name()).collect();
            let shared = match operation {
                Operation::LikeReel | Operation::LikePost => {
                    vec![Operation::LikeReel, Operation::LikePost]
                }
                Operation::UnlikeReel | Operation::UnlikePost => {
                    vec![Operation::UnlikeReel, Operation::UnlikePost]
                }
                _ => vec![operation],
            };
            assert_eq!(named, shared, "{operation:?}");
        }
        assert_eq!(Operation::named("SomeBadgeQuery"), None);
        assert_eq!(Operation::named(""), None);
    }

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
}
