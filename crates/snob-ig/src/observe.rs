use std::time::Duration;

use snob_core::budget::Via;
use snob_core::telemetry::Op;

use crate::allowlist::{Operation, Rest};
use crate::error::IgError;
use crate::web::{Ask, ReelsAsk};

#[derive(Clone, Copy)]
pub struct Asked<'a> {
    pub op: Op,
    pub via: Via,
    pub status: u16,
    pub waited: Option<Duration>,
    pub bytes: u64,
    pub page: Option<u16>,
    pub body: Option<&'a str>,
    pub error: Option<&'a IgError>,
}

impl Asked<'_> {
    pub fn of(op: Op, via: Via, status: u16) -> Self {
        Self {
            op,
            via,
            status,
            waited: None,
            bytes: 0,
            page: None,
            body: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Fetched {
    pub status: u16,
    pub bytes: u64,
    pub took: Duration,
    pub ok: bool,
}

pub trait Observer: Send + Sync {
    fn asked(&self, asked: &Asked<'_>);
    fn undecoded(&self, op: Op, body: &str);
    fn cooled(&self, cause: &IgError, for_how_long: Duration);
    fn waited(&self, owed: Duration);
    fn fetched(&self, fetched: &Fetched);
}

pub fn op_of(ask: &Ask) -> Op {
    match ask {
        Ask::Viewer => Op::Viewer,
        Ask::Tray => Op::Tray,
        Ask::Home { .. } => Op::Home,
        Ask::Pk { .. } => Op::PkOfName,
        Ask::Document { .. } => Op::Document,
        Ask::Query { operation, .. } => op_of_operation(*operation),
        Ask::Rest { read, .. } => op_of_rest(read),
        Ask::Navigation { .. } => Op::Navigation,
        Ask::Statuses { .. } => Op::ShowMany,
        Ask::Write { mutation, .. } => op_of_operation(Operation::of_write(*mutation)),
        Ask::Asset { .. } => Op::Asset,
        Ask::Reels(ReelsAsk::Home) => op_of_operation(Operation::ClipsHome),
        Ask::Reels(ReelsAsk::Page(_)) => op_of_operation(Operation::ClipsHomePage),
        Ask::Reels(ReelsAsk::Navigation) => Op::ReelsNavigation,
        Ask::Reels(ReelsAsk::Info(_)) => Op::MediaInfo,
        Ask::Reels(ReelsAsk::Comments(comments)) => op_of_operation(comments.operation()),
        Ask::Played(_) | Ask::StoryPlayed(_) => Op::PlayReport,
        Ask::StorySeen(_) => Op::StorySeen,
        Ask::SignedOut { .. } => Op::SignedOutProfile,
    }
}

pub fn op_of_operation(operation: Operation) -> Op {
    match operation {
        Operation::ProfilePage => Op::ProfilePage,
        Operation::HoverCard => Op::HoverCard,
        Operation::HighlightsTray => Op::HighlightsTray,
        Operation::HighlightsPage => Op::HighlightsPage,
        Operation::ReelGallery => Op::ReelGallery,
        Operation::ReelGalleryPage => Op::ReelGalleryPage,
        Operation::ReelStandalone => Op::ReelStandalone,
        Operation::StoriesTray => Op::StoriesTray,
        Operation::NoteBubble => Op::NoteBubble,
        Operation::SchoolPartnerBadge => Op::SchoolPartnerBadge,
        Operation::ProfilePosts => Op::ProfilePosts,
        Operation::ProfilePostsPage => Op::ProfilePostsPage,
        Operation::ProfileReels => Op::ProfileReels,
        Operation::ProfileReelsPage => Op::ProfileReelsPage,
        Operation::ProfileTagged => Op::ProfileTagged,
        Operation::ProfileTaggedPage => Op::ProfileTaggedPage,
        Operation::ProfileReposts => Op::ProfileReposts,
        Operation::ProfileRepostsPage => Op::ProfileRepostsPage,
        Operation::PostLikers => Op::PostLikers,
        Operation::ClipsHome => Op::ReelsHome,
        Operation::ClipsHomePage => Op::ReelsPage,
        Operation::ClipsSeedMedia => Op::ReelsSeed,
        Operation::ReelCommentsHeader => Op::ReelsCommentsHeader,
        Operation::ReelComments => Op::ReelsComments,
        Operation::ReelCommentsPage => Op::ReelsCommentsPage,
        Operation::ReelReplies => Op::ReelsReplies,
        Operation::Follow => Op::Follow,
        Operation::Unfollow => Op::Unfollow,
        Operation::LikeReel => Op::LikeReel,
        Operation::UnlikeReel => Op::UnlikeReel,
        Operation::HomeFeedPage => Op::HomeFeedPage,
        Operation::LikePost => Op::LikePost,
        Operation::UnlikePost => Op::UnlikePost,
        Operation::SavePost => Op::SavePost,
        Operation::UnsavePost => Op::UnsavePost,
        Operation::Repost => Op::Repost,
        Operation::UndoRepost => Op::UndoRepost,
        Operation::LikeStory => Op::LikeStory,
        Operation::StorySeen => Op::StorySeen,
        Operation::UnlikeStory => Op::UnlikeStory,
    }
}

pub fn op_of_rest(read: &Rest) -> Op {
    match read {
        Rest::Followers(_) => Op::Followers,
        Rest::Following(_) => Op::Following,
        Rest::MutualFollowers(_) => Op::MutualFollowers,
        Rest::MediaInfo(_) => Op::MediaInfo,
        Rest::Comments(_) => Op::Comments,
        Rest::Likers(_) => Op::Likers,
        Rest::Replies(..) => Op::Replies,
    }
}

pub(crate) fn op_named(name: Option<&str>) -> Op {
    let Some(name) = name else {
        return Op::Document;
    };
    if let Some(operation) = Operation::ALL
        .iter()
        .find(|operation| operation.friendly_name() == name)
    {
        return op_of_operation(*operation);
    }
    match name {
        "pk" => Op::PkOfName,
        "navigation" => Op::Navigation,
        "show_many" => Op::ShowMany,
        "graphql" => Op::Graphql,
        "followers" => Op::Followers,
        "following" => Op::Following,
        "mutual_followers" => Op::MutualFollowers,
        "media_info" => Op::MediaInfo,
        "comments" => Op::Comments,
        _ => Op::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use snob_core::Pk;

    use super::*;
    use crate::shortcode::{CommentPk, MediaPk};

    #[test]
    fn every_call_has_its_telemetry_name() {
        let mut named = BTreeSet::new();
        for operation in Operation::ALL {
            let op = op_of_operation(operation);
            assert_ne!(op, Op::Other, "{operation:?}");
            assert!(named.insert(op), "{operation:?} shares {op:?}");
            let first = Operation::named(operation.friendly_name()).expect("named");
            assert_eq!(
                op_named(Some(operation.friendly_name())),
                op_of_operation(first)
            );
        }
        let media = MediaPk::new(7);
        for read in [
            Rest::Followers(Pk::new(1)),
            Rest::Following(Pk::new(1)),
            Rest::MutualFollowers(Pk::new(1)),
            Rest::MediaInfo(media),
            Rest::Comments(media),
            Rest::Likers(media),
            Rest::Replies(media, CommentPk::new(8)),
        ] {
            let op = op_of_rest(&read);
            assert!(named.insert(op), "{read:?} shares {op:?}");
        }
        for ask in [
            Ask::Viewer,
            Ask::Tray,
            Ask::Home {
                tray: true,
                feed: false,
            },
            Ask::Pk { name: "x".into() },
            Ask::Document { path: "/".into() },
            Ask::Navigation { route: "/".into() },
            Ask::Statuses { pks: Vec::new() },
            Ask::Asset { url: "x".into() },
            Ask::Reels(ReelsAsk::Navigation),
            Ask::SignedOut { name: "x".into() },
        ] {
            let op = op_of(&ask);
            assert!(named.insert(op), "{ask:?} shares {op:?}");
        }
        assert!(named.insert(Op::PlayReport));
        named.insert(op_named(Some("graphql")));
        named.insert(op_named(Some("no such call")));
        let missing: Vec<&str> = Op::ALL
            .iter()
            .filter(|op| !named.contains(op))
            .map(|op| op.as_str())
            .collect();
        assert!(missing.is_empty(), "never told: {missing:?}");
        assert_eq!(named.len(), Op::ALL.len());
    }

    #[test]
    fn a_request_without_a_browser_is_named_as_its_time_is() {
        assert_eq!(op_named(None), Op::Document);
        assert_eq!(op_named(Some("followers")), Op::Followers);
        assert_eq!(op_named(Some("show_many")), Op::ShowMany);
        assert_eq!(op_named(Some("other")), Op::Other);
    }
}
